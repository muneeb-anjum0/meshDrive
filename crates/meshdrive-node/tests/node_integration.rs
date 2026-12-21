//! Storage-node integration tests: identity, ownership locks, auth,
//! `/internal/v1/` endpoints, quota concurrency, and restart recovery.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;

use meshdrive_core::{ByteCount, ChunkGenerationId, SecretString, hash_payload};
use meshdrive_node::auth::provision_node_credential_files;
use meshdrive_node::{NodeConfig, NodeError, NodeRuntime};
use meshdrive_protocol::{
    NodeCapacityResponse, NodeIdentityResponse, NodePayloadVerificationStatus,
    PayloadVerificationResponse, PayloadVerifyRequest, PayloadWriteResponse,
};
use meshdrive_storage::encode_dev_payload;
use tempfile::TempDir;
use tokio::sync::oneshot;

fn node_config(dir: &TempDir, name: &str, token: &str) -> NodeConfig {
    let mut cfg = NodeConfig::development_defaults(
        dir.path().join(format!("{name}-state")),
        dir.path().join(format!("{name}-root")),
    );
    cfg.node_name = name.to_owned();
    cfg.credential_token = Some(SecretString::new(token));
    cfg.quota_bytes = 4096;
    cfg.filesystem_safety_reserve_bytes = 0;
    cfg.max_payload_bytes = 2048;
    cfg
}

#[tokio::test]
async fn node_identity_persists_across_restart_and_locks_prevent_duplicate_root() {
    let dir = TempDir::new().unwrap();
    let cfg = node_config(&dir, "node-a", "token-a");

    let rt1 = NodeRuntime::start(cfg.clone()).await.unwrap();
    let id1 = rt1.node_id();

    // Second node against same state/storage_root must be rejected.
    let err = match NodeRuntime::start(cfg.clone()).await {
        Ok(_) => panic!("duplicate node ownership must be rejected"),
        Err(e) => e,
    };
    assert!(matches!(err, NodeError::Conflict(_)));

    drop(rt1);

    // Restart preserves the exact same NodeId.
    let rt2 = NodeRuntime::start(cfg).await.unwrap();
    assert_eq!(rt2.node_id(), id1);
}

#[tokio::test]
async fn node_http_put_get_head_verify_and_auth_isolation() {
    let dir = TempDir::new().unwrap();
    let token_path = dir.path().join("node.token");
    let verifier_path = dir.path().join("node.verifier");
    provision_node_credential_files(&token_path, &verifier_path).unwrap();
    let token = fs::read_to_string(&token_path).unwrap().trim().to_owned();

    let mut cfg = node_config(&dir, "node-auth", "unused");
    cfg.credential_token = None;
    cfg.quota_bytes = encode_dev_payload(b"hello-node-payload").len() as u64;
    cfg.credential_verifier_file = Some(verifier_path);

    let rt = NodeRuntime::start(cfg).await.unwrap();
    let node_id = rt.node_id();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    let client = reqwest::Client::new();

    // Unauthenticated & wrong-token requests are rejected.
    let unauth = client
        .get(format!("http://{addr}/internal/v1/identity"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    let wrong = client
        .get(format!("http://{addr}/internal/v1/identity"))
        .bearer_auth("wrong-node-token")
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Valid token succeeds.
    let ident: NodeIdentityResponse = client
        .get(format!("http://{addr}/internal/v1/identity"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ident.node_id, node_id);

    // PUT immutable payload -> 201 Created.
    let gen_id = ChunkGenerationId::new();
    let payload = encode_dev_payload(b"hello-node-payload");
    let len = payload.len() as u64;
    let digest = hash_payload(&payload);

    let put_res = client
        .put(format!("http://{addr}/internal/v1/chunks/{gen_id}"))
        .bearer_auth(&token)
        .header("content-length", len)
        .header("x-meshdrive-payload-digest", digest.to_string())
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(put_res.status(), reqwest::StatusCode::CREATED);
    let write_body: PayloadWriteResponse = put_res.json().await.unwrap();
    assert!(write_body.created);

    // Identical duplicate PUT -> 200 OK.
    let dup_res = client
        .put(format!("http://{addr}/internal/v1/chunks/{gen_id}"))
        .bearer_auth(&token)
        .header("content-length", len)
        .header("x-meshdrive-payload-digest", digest.to_string())
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(dup_res.status(), reqwest::StatusCode::OK);
    let dup_body: PayloadWriteResponse = dup_res.json().await.unwrap();
    assert!(!dup_body.created);

    // Conflicting PUT -> 409 Conflict.
    let other_payload = encode_dev_payload(b"different-bytes");
    let other_digest = hash_payload(&other_payload);
    let conflict_res = client
        .put(format!("http://{addr}/internal/v1/chunks/{gen_id}"))
        .bearer_auth(&token)
        .header("content-length", other_payload.len() as u64)
        .header("x-meshdrive-payload-digest", other_digest.to_string())
        .body(other_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(conflict_res.status(), reqwest::StatusCode::CONFLICT);

    // HEAD & GET & POST /verify.
    let head_res = client
        .head(format!("http://{addr}/internal/v1/chunks/{gen_id}"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(head_res.status(), reqwest::StatusCode::OK);

    let get_bytes = client
        .get(format!("http://{addr}/internal/v1/chunks/{gen_id}"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(get_bytes.as_ref(), payload.as_slice());

    let ver: PayloadVerificationResponse = client
        .post(format!("http://{addr}/internal/v1/chunks/{gen_id}/verify"))
        .bearer_auth(&token)
        .json(&PayloadVerifyRequest {
            expected_length: ByteCount::new(len),
            expected_digest: digest,
        })
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ver.status, NodePayloadVerificationStatus::Valid);

    let _ = tx.send(());
    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn node_quota_enforces_concurrent_admissions_and_reconstructs_on_restart() {
    let dir = TempDir::new().unwrap();
    let mut cfg = node_config(&dir, "quota-node", "quota-token");
    cfg.quota_bytes = 256;
    cfg.max_payload_bytes = 256;
    cfg.max_concurrent_writes = 8;

    let rt = NodeRuntime::start(cfg.clone()).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    let client = Arc::new(reqwest::Client::new());
    let mut tasks = Vec::new();
    for i in 0..4u8 {
        let c = Arc::clone(&client);
        tasks.push(tokio::spawn(async move {
            let gen_id = ChunkGenerationId::new();
            let payload = encode_dev_payload(&[i; 100]); // ~108 bytes each -> max 2 fit in 256B
            let digest = hash_payload(&payload);
            c.put(format!("http://{addr}/internal/v1/chunks/{gen_id}"))
                .bearer_auth("quota-token")
                .header("content-length", payload.len() as u64)
                .header("x-meshdrive-payload-digest", digest.to_string())
                .body(payload)
                .send()
                .await
                .unwrap()
                .status()
        }));
    }

    let mut created = 0usize;
    let mut exhausted = 0usize;
    for t in tasks {
        match t.await.unwrap() {
            reqwest::StatusCode::CREATED => created += 1,
            reqwest::StatusCode::INSUFFICIENT_STORAGE => exhausted += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(created, 2);
    assert_eq!(exhausted, 2);

    let _ = tx.send(());
    handle.await.unwrap().unwrap();

    // Restart node and verify managed_payload_bytes is reconstructed from disk.
    let rt2 = NodeRuntime::start(cfg).await.unwrap();
    let (tx2, rx2) = oneshot::channel();
    let (addr2, handle2) = rt2
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx2)
        .await
        .unwrap();

    let cap: NodeCapacityResponse = client
        .get(format!("http://{addr2}/internal/v1/capacity"))
        .bearer_auth("quota-token")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(cap.managed_payload_bytes.as_u64() >= 200);

    let _ = tx2.send(());
    handle2.await.unwrap().unwrap();
}

#[tokio::test]
async fn malformed_or_mismatched_identity_never_regenerates() {
    let dir = TempDir::new().unwrap();
    let cfg = node_config(&dir, "identity", "token");
    drop(NodeRuntime::start(cfg.clone()).await.unwrap());
    for invalid in [meshdrive_core::NodeId::new().to_string(), "broken".into()] {
        let path = cfg.state_dir.join("node.id");
        fs::write(&path, &invalid).unwrap();
        assert!(NodeRuntime::start(cfg.clone()).await.is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), invalid);
    }
}

#[tokio::test]
async fn lost_identity_pair_cannot_relabel_existing_storage() {
    let dir = TempDir::new().unwrap();
    let cfg = node_config(&dir, "lost", "secret");
    drop(NodeRuntime::start(cfg.clone()).await.unwrap());
    fs::remove_file(cfg.state_dir.join("node.id")).unwrap();
    fs::remove_file(cfg.storage_root.join(".meshdrive-node-id")).unwrap();
    assert!(matches!(
        NodeRuntime::start(cfg).await,
        Err(NodeError::Conflict(_))
    ));
}

#[tokio::test]
async fn invalid_payloads_do_not_publish_or_leak_quota() {
    let dir = TempDir::new().unwrap();
    let cfg = node_config(&dir, "input", "secret");
    let rt = NodeRuntime::start(cfg).await.unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();
    let client = reqwest::Client::new();
    let base = format!("http://{addr}/internal/v1");
    let url = format!("{base}/chunks/{}", ChunkGenerationId::new());
    for (body, status) in [(vec![], 400), (vec![1; 2049], 413), (vec![2; 1024], 400)] {
        let response = client
            .put(&url)
            .bearer_auth("secret")
            .header(
                "x-meshdrive-payload-digest",
                hash_payload(b"wrong").to_string(),
            )
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), status);
        assert_eq!(
            client
                .head(&url)
                .bearer_auth("secret")
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            404
        );
    }
    let cap: NodeCapacityResponse = client
        .get(format!("{base}/capacity"))
        .bearer_auth("secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (cap.reserved_bytes, cap.managed_payload_bytes),
        (ByteCount::ZERO, ByteCount::ZERO)
    );
    tx.send(()).unwrap();
    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn interrupted_and_short_writes_release_capacity_without_publication() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let dir = TempDir::new().unwrap();
    let cfg = node_config(&dir, "interrupt", "secret");
    let rt = NodeRuntime::start(cfg.clone()).await.unwrap();
    let id = ChunkGenerationId::new();
    let request = |body| {
        Request::put(format!("/internal/v1/chunks/{id}"))
            .header("authorization", "Bearer secret")
            .header("content-length", 4)
            .header(
                "x-meshdrive-payload-digest",
                hash_payload(b"test").to_string(),
            )
            .body(body)
            .unwrap()
    };
    let partial = Body::from_stream(
        futures_util::stream::once(async { Ok::<_, std::io::Error>("te") })
            .chain(futures_util::stream::pending()),
    );
    use futures_util::StreamExt;
    let mut future = Box::pin(rt.router().oneshot(request(partial)));
    assert!(
        future
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            .is_pending()
    );
    drop(future);
    let response = rt
        .router()
        .oneshot(request(Body::from("te")))
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(
        fs::read_dir(cfg.storage_root.join("payloads"))
            .unwrap()
            .count(),
        0
    );
    let response = rt
        .router()
        .oneshot(
            Request::get("/internal/v1/capacity")
                .header("authorization", "Bearer secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let cap: NodeCapacityResponse = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(cap.reserved_bytes, ByteCount::ZERO);
}

#[test]
fn outstanding_reservations_reduce_headroom_and_unwinding_is_conservative() {
    use meshdrive_node::capacity::QuotaManager;
    let dir = TempDir::new().unwrap();
    let quota =
        QuotaManager::open(meshdrive_core::NodeId::new(), dir.path().into(), 100, 0).unwrap();
    let pending = quota.try_reserve(70).unwrap();
    assert!(quota.try_reserve(31).is_err());
    assert_eq!(quota.snapshot().unwrap().allocatable_bytes.as_u64(), 30);
    drop(pending);
    let pending = quota.try_reserve(100).unwrap();
    assert!(
        std::panic::catch_unwind(move || {
            let _unsettled = pending;
            panic!("simulated publication panic");
        })
        .is_err()
    );
    assert!(quota.try_reserve(1).is_err());
    assert_eq!(quota.snapshot().unwrap().reserved_bytes, ByteCount::ZERO);
}

#[tokio::test]
async fn aborted_node_driver_closes_retained_router_and_keeps_owned_locks() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let dir = TempDir::new().unwrap();
    let cfg = node_config(&dir, "abort", "secret");
    let runtime = NodeRuntime::start(cfg.clone()).await.unwrap();
    let router = runtime.router();
    let (_tx, rx) = oneshot::channel();
    let (_, driver) = runtime
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();
    driver.abort();
    assert!(driver.await.unwrap_err().is_cancelled());
    let request = Request::get("/internal/v1/identity")
        .header("authorization", "Bearer secret")
        .body(Body::empty())
        .unwrap();
    assert_eq!(router.clone().oneshot(request).await.unwrap().status(), 503);
    assert!(matches!(
        NodeRuntime::start(cfg.clone()).await,
        Err(NodeError::Conflict(_))
    ));
    drop(router);
    NodeRuntime::start(cfg).await.unwrap();
}
