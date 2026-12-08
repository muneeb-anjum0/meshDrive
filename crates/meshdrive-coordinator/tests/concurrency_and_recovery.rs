//! Concurrency, persistent deduplication, fault-injection, and restart-recovery tests.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bytes::Bytes;
use futures_util::stream;
use http_body_util::BodyExt;
use meshdrive_coordinator::services::CoordinatorFaultPoint;
use meshdrive_coordinator::{CoordinatorConfig, CoordinatorError, CoordinatorRuntime};
use meshdrive_core::{ByteCount, ChunkGenerationId, ChunkId, SecretString, hash_plaintext_chunk};
use meshdrive_protocol::{FileListResponse, FileMetadata, TransferListResponse};
use tempfile::TempDir;
use tokio::sync::Barrier;
use tower::ServiceExt;
use uuid::Uuid;

fn test_config(dir: &TempDir) -> CoordinatorConfig {
    let mut cfg = CoordinatorConfig::development_defaults(
        dir.path().join("state"),
        dir.path().join("payloads"),
    );
    cfg.chunk_size_bytes = 64;
    cfg.max_upload_bytes = 1024 * 1024;
    cfg.max_concurrent_uploads = 8;
    cfg.admin_token = Some(SecretString::new("concurrency-test-token"));
    cfg
}

#[tokio::test]
async fn concurrent_identical_uploads_deduplicate_to_single_canonical_chunk() {
    let dir = TempDir::new().unwrap();
    let rt = Arc::new(
        CoordinatorRuntime::start(test_config(&dir), true)
            .await
            .unwrap(),
    );
    let payload = vec![0x3a_u8; 100];
    let n = 4;
    let barrier = Arc::new(Barrier::new(n));

    let mut handles = Vec::new();
    for i in 0..n {
        let rt = Arc::clone(&rt);
        let b = Arc::clone(&barrier);
        let data = payload.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            let s = stream::iter(vec![Ok::<Bytes, std::io::Error>(Bytes::from(data))]);
            rt.services()
                .ingest_upload(&format!("concurrent-{i}.bin"), None, None, None, s)
                .await
        }));
    }

    for h in handles {
        let (meta, created) = h.await.unwrap().unwrap();
        assert!(created);
        assert_eq!(meta.size_bytes.as_u64(), 100);
    }

    let chunk_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chunks WHERE state = 'ACTIVE'")
        .fetch_one(rt.repo().pool())
        .await
        .unwrap();
    // 100 bytes with chunk_size 64 = exactly 2 canonical chunks, shared across all 4 files
    assert_eq!(chunk_count, 2);
}

#[tokio::test]
async fn stale_creation_claim_cannot_activate_generation() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let cid = ChunkId::new();
    let gid = ChunkGenerationId::new();
    let now = "2026-12-09T00:00:00Z";

    sqlx::query(
        "INSERT INTO chunks (chunk_id, plaintext_digest, plaintext_length, claim_attempt_id, expected_generation_id, state, created_at, updated_at)
         VALUES (?, ?, 10, ?, ?, 'CREATING', ?, ?)",
    )
    .bind(cid.to_string())
    .bind("ab".repeat(32))
    .bind(Uuid::new_v4().hyphenated().to_string())
    .bind(gid.to_string())
    .bind(now)
    .bind(now)
    .execute(rt.repo().pool())
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO chunk_generations (generation_id, chunk_id, payload_format, state, created_at)
         VALUES (?, ?, 'development_plaintext_v1', 'CREATING', ?)",
    )
    .bind(gid.to_string())
    .bind(cid.to_string())
    .bind(now)
    .execute(rt.repo().pool())
    .await
    .unwrap();

    let wrong_attempt = Uuid::new_v4();
    let activated = rt
        .repo()
        .activate_claimed_generation(
            cid,
            gid,
            wrong_attempt,
            meshdrive_core::hash_payload(b"x"),
            ByteCount::new(26),
        )
        .await
        .unwrap();
    assert!(!activated);
}

#[tokio::test]
async fn restart_recovers_committed_files_aborts_pending_uploads_and_keeps_dedup() {
    let dir = TempDir::new().unwrap();
    let data = b"persistent-dedup-and-restart-recovery-payload".to_vec();
    let digest = hash_plaintext_chunk(&data);

    let file_id = {
        let rt = CoordinatorRuntime::start(test_config(&dir), true)
            .await
            .unwrap();
        let app = rt.router();

        // Commit a real file
        let res = app
            .oneshot(
                Request::post("/api/v1/files")
                    .header(header::AUTHORIZATION, "Bearer concurrency-test-token")
                    .header("x-file-name", "persisted.bin")
                    .body(Body::from(data.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let meta: FileMetadata =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();

        // Simulate an interrupted upload left in RECEIVING + a CREATING claim
        let now = "2026-12-09T00:00:00Z";
        sqlx::query(
            "INSERT INTO uploads (upload_id, target_file_name, bytes_received, state, created_at, updated_at)
             VALUES (?, 'interrupted.bin', 10, 'RECEIVING', ?, ?)",
        )
        .bind(meshdrive_core::UploadId::new().to_string())
        .bind(now)
        .bind(now)
        .execute(rt.repo().pool())
        .await
        .unwrap();

        rt.repo().close().await;
        meta.file_id
    };

    // Restart coordinator on same state_dir & payload_dir
    let rt2 = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let app2 = rt2.router();

    // Committed file survived restart
    let list_res = app2
        .clone()
        .oneshot(
            Request::get("/api/v1/files")
                .header(header::AUTHORIZATION, "Bearer concurrency-test-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let list: FileListResponse =
        serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.files[0].file_id, file_id);

    // Interrupted upload was reconciled to ABORTED
    let tr_res = app2
        .clone()
        .oneshot(
            Request::get("/api/v1/transfers")
                .header(header::AUTHORIZATION, "Bearer concurrency-test-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let tr: TransferListResponse =
        serde_json::from_slice(&tr_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        tr.transfers
            .iter()
            .any(|t| t.target_file_name == "interrupted.bin" && t.state == "ABORTED")
    );

    // Uploading identical content after restart reuses the existing canonical chunk (no new chunks created)
    let before_chunks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chunks")
        .fetch_one(rt2.repo().pool())
        .await
        .unwrap();
    let res2 = app2
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, "Bearer concurrency-test-token")
                .header("x-file-name", "persisted-copy.bin")
                .body(Body::from(data))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::CREATED);
    let meta2: FileMetadata =
        serde_json::from_slice(&res2.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(meta2.file_plaintext_digest, digest);

    let after_chunks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chunks")
        .fetch_one(rt2.repo().pool())
        .await
        .unwrap();
    assert_eq!(before_chunks, after_chunks);
}

#[tokio::test]
async fn fault_injection_before_commit_never_exposes_partial_file() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let data = b"fault-injection-coordinator-data".to_vec();

    for fp in [
        CoordinatorFaultPoint::AfterUploadCreate,
        CoordinatorFaultPoint::AfterClaimPersist,
        CoordinatorFaultPoint::AfterPayloadPublish,
        CoordinatorFaultPoint::AfterGenActivate,
        CoordinatorFaultPoint::AfterManifestStage,
        CoordinatorFaultPoint::BeforeFinalCommit,
    ] {
        let svc = rt.services().clone().with_fault_hook(Arc::new(move |p| {
            if p == fp {
                Err(CoordinatorError::Internal("injected".to_owned()))
            } else {
                Ok(())
            }
        }));
        let s = stream::iter(vec![Ok::<Bytes, std::io::Error>(Bytes::from(data.clone()))]);
        assert!(
            svc.ingest_upload("never-committed.bin", None, None, None, s)
                .await
                .is_err()
        );
        let files = rt.services().list_files(None, None, None).await.unwrap();
        assert_eq!(files.total, 0);
    }

    // Subsequent normal upload succeeds cleanly
    let s = stream::iter(vec![Ok::<Bytes, std::io::Error>(Bytes::from(data))]);
    let (meta, created) = rt
        .services()
        .ingest_upload("clean-after-faults.bin", None, None, None, s)
        .await
        .unwrap();
    assert!(created);
    assert_eq!(meta.name, "clean-after-faults.bin");
}
