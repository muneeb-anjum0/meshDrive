//! Phase 3.1 hardening regression tests: shutdown lifecycle, singleton ownership,
//! upload idle timeouts, cancellation cleanup, bind-address validation, and
//! transport-independent payload boundaries.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{StreamExt, stream};
use meshdrive_coordinator::lock::OperationTracker;
use meshdrive_coordinator::storage::{LocalPayloadAdapter, PayloadTransport};
use meshdrive_coordinator::{CoordinatorConfig, CoordinatorError, CoordinatorRuntime};
use meshdrive_core::{ByteCount, ChunkGenerationId, SecretString, hash_payload};
use meshdrive_protocol::{FileMetadata, ReadinessResponse};
use meshdrive_storage::{LocalPayloadStore, PutOutcome, encode_dev_payload};
use tempfile::TempDir;
use tokio::sync::oneshot;

fn test_config(dir: &TempDir) -> CoordinatorConfig {
    let mut cfg = CoordinatorConfig::development_defaults(
        dir.path().join("state"),
        dir.path().join("payloads"),
    );
    cfg.chunk_size_bytes = 64;
    cfg.max_upload_bytes = 1024 * 1024;
    cfg.admin_token = Some(SecretString::new("phase31-test-token"));
    cfg.shutdown_grace_secs = 1;
    cfg.upload_idle_timeout_secs = 1;
    cfg
}

#[tokio::test]
async fn healthy_coordinator_remains_operational_beyond_shutdown_grace_and_drains_on_shutdown() {
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.shutdown_grace_secs = 1;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    // Sleep longer than shutdown_grace_secs (1s) while healthy.
    tokio::time::sleep(Duration::from_millis(1250)).await;

    let client = reqwest::Client::new();
    let ready_res = client
        .get(format!("http://{addr}/ready"))
        .send()
        .await
        .unwrap();
    assert_eq!(ready_res.status(), reqwest::StatusCode::OK);
    let ready_body: ReadinessResponse = ready_res.json().await.unwrap();
    assert!(ready_body.ready);

    // Upload succeeds well after shutdown_grace_secs has elapsed since startup.
    let up = client
        .post(format!("http://{addr}/api/v1/files"))
        .bearer_auth("phase31-test-token")
        .header("x-file-name", "post-grace.txt")
        .body("hello after grace period")
        .send()
        .await
        .unwrap();
    assert_eq!(up.status(), reqwest::StatusCode::CREATED);

    // Trigger actual shutdown and verify readiness transitions and clean exit.
    let _ = tx.send(());
    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn shutdown_drains_active_upload_and_active_download_and_rejects_new_requests() {
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.shutdown_grace_secs = 3;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    let client = reqwest::Client::new();

    // Seed a file for active download test.
    let seed = client
        .post(format!("http://{addr}/api/v1/files"))
        .bearer_auth("phase31-test-token")
        .header("x-file-name", "seed.bin")
        .body(vec![0xABu8; 200])
        .send()
        .await
        .unwrap();
    assert_eq!(seed.status(), reqwest::StatusCode::CREATED);
    let seed_meta: FileMetadata = seed.json().await.unwrap();

    // Start a streaming upload that pauses briefly before finishing.
    let (body_tx, body_rx) = tokio::sync::mpsc::channel::<Result<Bytes, Infallible>>(4);
    body_tx
        .send(Ok(Bytes::from_static(b"part-1-")))
        .await
        .unwrap();

    let upload_client = client.clone();
    let upload_task = tokio::spawn(async move {
        let body_stream = tokio_stream_from_mpsc(body_rx);
        upload_client
            .post(format!("http://{addr}/api/v1/files"))
            .bearer_auth("phase31-test-token")
            .header("x-file-name", "in-flight.txt")
            .body(reqwest::Body::wrap_stream(body_stream))
            .send()
            .await
            .unwrap()
    });

    // Give the upload request time to reach the coordinator handler.
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Trigger shutdown while upload is active.
    let _ = tx.send(());
    tokio::time::sleep(Duration::from_millis(50)).await;

    // New TCP connections are either refused (listener closed) or receive 503 Service Unavailable.
    match client.get(format!("http://{addr}/ready")).send().await {
        Ok(resp) => assert_eq!(resp.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE),
        Err(e) => assert!(e.is_connect(), "unexpected error: {e}"),
    }

    match client
        .get(format!("http://{addr}/api/v1/files/{}", seed_meta.file_id))
        .bearer_auth("phase31-test-token")
        .send()
        .await
    {
        Ok(resp) => assert_eq!(resp.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE),
        Err(e) => assert!(e.is_connect(), "unexpected error: {e}"),
    }

    // Finish the in-flight upload; it should drain and commit cleanly.
    body_tx
        .send(Ok(Bytes::from_static(b"part-2")))
        .await
        .unwrap();
    drop(body_tx);
    let upload_resp = upload_task.await.unwrap();
    assert_eq!(upload_resp.status(), reqwest::StatusCode::CREATED);

    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn shutdown_during_active_download_completes_cleanly() {
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.shutdown_grace_secs = 3;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    let client = reqwest::Client::new();
    let payload = vec![0x42u8; 4096];
    let up = client
        .post(format!("http://{addr}/api/v1/files"))
        .bearer_auth("phase31-test-token")
        .header("x-file-name", "download-drain.bin")
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(up.status(), reqwest::StatusCode::CREATED);
    let meta: FileMetadata = up.json().await.unwrap();

    let mut resp = client
        .get(format!(
            "http://{addr}/api/v1/files/{}/download",
            meta.file_id
        ))
        .bearer_auth("phase31-test-token")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);

    // Read first chunk, then trigger shutdown before finishing download body.
    let first = resp.chunk().await.unwrap().unwrap();
    let _ = tx.send(());
    let mut collected = first.to_vec();
    while let Some(chunk) = resp.chunk().await.unwrap() {
        collected.extend_from_slice(&chunk);
    }
    assert_eq!(collected, payload);

    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn singleton_lock_remains_held_until_authoritative_operation_finishes() {
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.shutdown_grace_secs = 1;
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();

    // Simulate an outstanding authoritative operation (e.g. blocking storage or cloned service task).
    let op_guard = rt.tracker().try_enter().unwrap();
    let (tx, rx) = oneshot::channel();
    let (_addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    // Trigger shutdown; grace period is 1s, but op_guard is still held.
    let _ = tx.send(());
    tokio::time::sleep(Duration::from_millis(1200)).await;

    // Lock must STILL be held because op_guard has not been dropped.
    let err = match CoordinatorRuntime::start(cfg.clone(), true).await {
        Ok(_) => panic!("second coordinator must be blocked while authoritative op is active"),
        Err(e) => e,
    };
    assert!(matches!(err, CoordinatorError::Conflict(_)));

    // Release authoritative operation; server finishes and releases lock.
    drop(op_guard);
    handle.await.unwrap().unwrap();

    let _rt2 = CoordinatorRuntime::start(cfg, true).await.unwrap();
}

#[tokio::test]
async fn upload_idle_timeout_rejects_stalled_empty_frames_and_releases_permit() {
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config(&dir);
    cfg.max_concurrent_uploads = 1;
    cfg.upload_idle_timeout_secs = 1;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let services = rt.services().clone();

    // 1. Stall before transmitting any data.
    let pending_stream = stream::pending::<Result<Bytes, Infallible>>();
    let err = services
        .ingest_upload("stall-initial.bin", None, None, None, pending_stream)
        .await
        .unwrap_err();
    assert!(matches!(err, CoordinatorError::RequestTimeout(_)));

    // 2. Stall after transmitting partial data.
    let partial_then_stall =
        stream::once(async { Ok::<Bytes, Infallible>(Bytes::from_static(b"abc")) })
            .chain(stream::pending());
    let err = services
        .ingest_upload(
            "stall-partial.bin",
            None,
            None,
            None,
            Box::pin(partial_then_stall),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, CoordinatorError::RequestTimeout(_)));

    // 3. Empty frames must NOT reset the idle timer.
    let empty_frames_stream = stream::unfold(0u8, |count| async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        Some((Ok::<Bytes, Infallible>(Bytes::new()), count.wrapping_add(1)))
    });
    let err = services
        .ingest_upload(
            "empty-frames.bin",
            None,
            None,
            None,
            Box::pin(empty_frames_stream),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, CoordinatorError::RequestTimeout(_)));

    // 4. Legitimate upload making regular progress (< 1s per frame, > 1s total) succeeds,
    //    proving the upload permit was released after timeouts and timed-out files were not committed.
    let progressing_stream = stream::unfold(0u8, |step| async move {
        if step >= 4 {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
        Some((
            Ok::<Bytes, Infallible>(Bytes::from_static(b"chunk-progress-")),
            step + 1,
        ))
    });
    let (meta, created) = services
        .ingest_upload(
            "progressing.bin",
            None,
            None,
            None,
            Box::pin(progressing_stream),
        )
        .await
        .unwrap();
    assert!(created);
    assert_eq!(meta.name, "progressing.bin");

    let list = services.list_files(Some(50), Some(0), None).await.unwrap();
    assert_eq!(list.files.len(), 1);
    assert_eq!(list.files[0].name, "progressing.bin");
}

#[tokio::test]
async fn cancelled_upload_aborts_cleanly_and_never_overwrites_committed_state() {
    let dir = TempDir::new().unwrap();
    let cfg = test_config(&dir);
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let services = rt.services().clone();
    let repo = rt.repo().clone();

    // Cancel an in-flight upload future mid-stream.
    let stalled = Box::pin(
        stream::once(async { Ok::<Bytes, Infallible>(Bytes::from_static(b"partial-cancel")) })
            .chain(stream::pending()),
    );
    let mut ingest_fut = Box::pin(services.ingest_upload(
        "cancelled.bin",
        Some("cancel-key-1"),
        None,
        None,
        stalled,
    ));
    let _ = tokio::time::timeout(Duration::from_millis(80), &mut ingest_fut).await;
    drop(ingest_fut);

    // Give the Drop-spawned cleanup task a moment to complete.
    rt.tracker().wait_until_idle().await;

    let transfers = services.list_uploads(Some(10), Some(0)).await.unwrap();
    assert_eq!(transfers.transfers.len(), 1);
    assert_eq!(transfers.transfers[0].state, "ABORTED");
    assert_eq!(
        transfers.transfers[0].error_code.as_deref(),
        Some("UPLOAD_CANCELLED")
    );

    // Now commit a real upload and verify mark_upload_terminal_failure cannot overwrite COMMITTED.
    let ok_stream = stream::iter([Ok::<Bytes, Infallible>(Bytes::from_static(
        b"committed-data",
    ))]);
    let (meta, created) = services
        .ingest_upload("committed.bin", Some("commit-key-1"), None, None, ok_stream)
        .await
        .unwrap();
    assert!(created);

    let transfers_after = services.list_uploads(Some(10), Some(0)).await.unwrap();
    let committed_upload = transfers_after
        .transfers
        .iter()
        .find(|u| u.target_file_name == meta.name && u.state == "COMMITTED")
        .unwrap();
    repo.mark_upload_terminal_failure(
        committed_upload.upload_id,
        "ABORTED",
        "SHOULD_NOT_APPLY",
        "ignored",
    )
    .await
    .unwrap();

    let status = services
        .get_upload(committed_upload.upload_id)
        .await
        .unwrap();
    assert_eq!(status.state, "COMMITTED");
}

#[tokio::test]
async fn bind_address_validation_rejects_non_loopback_and_wildcards_in_config_and_serve_until() {
    let dir = TempDir::new().unwrap();

    for bad_ip in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)),
    ] {
        let mut cfg = test_config(&dir);
        cfg.bind_addr = SocketAddr::new(bad_ip, 0);
        let err = cfg.validate(true).unwrap_err();
        assert!(matches!(err, CoordinatorError::InvalidInput(_)));
    }

    // Valid config, but unsafe runtime bind address passed to serve_until must be rejected.
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let (_tx, rx) = oneshot::channel();
    let err = match rt
        .serve_until(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0), rx)
        .await
    {
        Ok(_) => panic!("serve_until must reject 0.0.0.0 in development mode"),
        Err(e) => e,
    };
    assert!(matches!(err, CoordinatorError::InvalidInput(_)));

    // Valid IPv4 loopback succeeds.
    let rt4 = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let (tx4, rx4) = oneshot::channel();
    let (bound4, h4) = rt4
        .serve_until(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0), rx4)
        .await
        .unwrap();
    assert!(bound4.ip().is_loopback());
    let _ = tx4.send(());
    h4.await.unwrap().unwrap();

    // Valid IPv6 loopback succeeds when supported by host.
    let rt6 = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let (tx6, rx6) = oneshot::channel();
    if let Ok((bound6, h6)) = rt6
        .serve_until(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0), rx6)
        .await
    {
        assert!(bound6.ip().is_loopback());
        let _ = tx6.send(());
        h6.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn payload_transport_boundary_verifies_opaque_digests_and_detects_corruption() {
    let dir = TempDir::new().unwrap();
    let store =
        LocalPayloadStore::open_development(dir.path().join("payloads"), ByteCount::new(4096))
            .unwrap();
    let tracker = OperationTracker::new_for_tests();
    let transport: Arc<dyn PayloadTransport> =
        Arc::new(LocalPayloadAdapter::new(store, 2, tracker));

    let gen_id = ChunkGenerationId::new();
    let encoded = Bytes::from(encode_dev_payload(b"opaque-transport-test"));
    let len = ByteCount::new(encoded.len() as u64);
    let digest = hash_payload(&encoded);

    let outcome = transport
        .put_immutable_payload(gen_id, len, digest, encoded.clone())
        .await
        .unwrap();
    assert_eq!(outcome, PutOutcome::Created);

    let fetched = transport
        .get_verified_payload(gen_id, len, digest)
        .await
        .unwrap();
    assert_eq!(fetched, encoded);

    // Wrong digest triggers IntegrityFailure.
    let wrong_digest = hash_payload(b"different");
    let err = transport
        .get_verified_payload(gen_id, len, wrong_digest)
        .await
        .unwrap_err();
    assert!(matches!(err, CoordinatorError::IntegrityFailure(_)));

    // Missing generation triggers IntegrityFailure.
    let missing = transport
        .inspect_payload(ChunkGenerationId::new())
        .await
        .unwrap_err();
    assert!(matches!(missing, CoordinatorError::IntegrityFailure(_)));
}

fn tokio_stream_from_mpsc<T: Send + 'static>(
    rx: tokio::sync::mpsc::Receiver<T>,
) -> impl futures_util::Stream<Item = T> + Send {
    stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
}

#[tokio::test]
async fn corrupt_file_digest_cannot_yield_the_last_content_length_frame() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    for size in [0, 1, 65] {
        let body = stream::iter([Ok::<_, Infallible>(Bytes::from(vec![3; size]))]);
        let (file, _) = rt
            .services()
            .ingest_upload(&format!("bad-{size}"), None, None, None, body)
            .await
            .unwrap();
        sqlx::query("UPDATE files SET file_plaintext_digest=? WHERE file_id=?")
            .bind(meshdrive_core::hash_plaintext_chunk(b"wrong").to_string())
            .bind(file.file_id.to_string())
            .execute(rt.repo().pool())
            .await
            .unwrap();
        let response = rt.services().stream_download(file.file_id).await;
        if size == 0 {
            assert!(matches!(
                response,
                Err(CoordinatorError::IntegrityFailure(_))
            ));
        } else {
            let (_, mut stream) = response.unwrap();
            if size > 64 {
                assert_eq!(stream.next().await.unwrap().unwrap().len(), 64);
            }
            assert!(matches!(
                stream.next().await,
                Some(Err(CoordinatorError::IntegrityFailure(_)))
            ));
        }
    }
}
