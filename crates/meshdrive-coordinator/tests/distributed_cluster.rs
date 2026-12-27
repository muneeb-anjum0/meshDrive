//! Phase 4 distributed cluster integration tests:
//! lifecycle admission closure, SSRF endpoint validation, 3-node enrollment,
//! remote upload/download/dedup, node outage & recovery, and coordinator restart.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;

use meshdrive_coordinator::cluster::validate_node_endpoint;
use meshdrive_coordinator::config::StorageMode;
use meshdrive_coordinator::{CoordinatorConfig, CoordinatorError, CoordinatorRuntime};
use meshdrive_core::SecretString;
use meshdrive_node::{NodeConfig, NodeRuntime};
use meshdrive_protocol::{
    ClusterSummaryResponse, EnrollNodeRequest, FileMetadata, NodeListResponse, NodeObservedHealth,
};
use tempfile::TempDir;
use tokio::sync::oneshot;

struct TestNode {
    node_id: meshdrive_core::NodeId,
    addr: SocketAddr,
    token_path: PathBuf,
    cfg: NodeConfig,
    shutdown_tx: Option<oneshot::Sender<()>>,
    handle: Option<tokio::task::JoinHandle<Result<(), meshdrive_node::NodeError>>>,
}

async fn spawn_node(dir: &TempDir, name: &str, token: &str) -> TestNode {
    let mut cfg = NodeConfig::development_defaults(
        dir.path().join(format!("{name}-state")),
        dir.path().join(format!("{name}-root")),
    );
    cfg.node_name = name.to_owned();
    cfg.credential_token = Some(SecretString::new(token));
    cfg.quota_bytes = 10 * 1024 * 1024;
    cfg.filesystem_safety_reserve_bytes = 0;

    let rt = NodeRuntime::start(cfg.clone()).await.unwrap();
    let node_id = rt.node_id();
    use std::os::unix::fs::OpenOptionsExt;
    let token_path = dir
        .path()
        .join("coord-state/credentials")
        .join(node_id.to_string());
    fs::create_dir_all(token_path.parent().unwrap()).unwrap();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&token_path)
        .unwrap();
    std::io::Write::write_all(&mut file, token.as_bytes()).unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    TestNode {
        node_id,
        addr,
        token_path,
        cfg,
        shutdown_tx: Some(tx),
        handle: Some(handle),
    }
}

fn coord_remote_config(dir: &TempDir) -> CoordinatorConfig {
    let mut cfg = CoordinatorConfig::development_defaults(
        dir.path().join("coord-state"),
        dir.path().join("coord-local-unused"),
    );
    cfg.default_replication_factor = Some(meshdrive_core::ReplicationFactor::new(1).unwrap());
    cfg.storage_mode = StorageMode::RemoteCluster;
    cfg.chunk_size_bytes = 128;
    cfg.max_upload_bytes = 1024 * 1024;
    cfg.admin_token = Some(SecretString::new("cluster-admin-token"));
    cfg.health_failure_threshold = 2;
    cfg.health_poll_interval_secs = 60;
    cfg
}

#[tokio::test]
async fn lifecycle_controller_rejects_new_admission_after_close_and_runtime_drop() {
    let dir = TempDir::new().unwrap();
    let cfg = coord_remote_config(&dir);
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let services = rt.services().clone();

    // Dropping unused runtime closes admission immediately.
    drop(rt);
    assert!(matches!(
        services
            .stream_download(meshdrive_core::FileId::new())
            .await,
        Err(CoordinatorError::ServiceUnavailable(_))
    ));
    let err = services.cluster_summary().await.unwrap_err();
    assert!(matches!(err, CoordinatorError::ServiceUnavailable(_)));
}

#[test]
fn endpoint_validation_prevents_ssrf_and_embedded_credentials() {
    assert!(validate_node_endpoint("http://127.0.0.1:9001", false).is_ok());
    assert!(validate_node_endpoint("http://localhost:9001", false).is_ok());
    assert!(validate_node_endpoint("http://node-a:9001", false).is_err());
    assert!(validate_node_endpoint("http://node-a:9001", true).is_ok());

    for bad in [
        "http://127.0.0.1:0",
        "http://127.0.0.1:9001/hidden/..",
        "http://@localhost:9001",
        "https://127.0.0.1:9001",
        "http://user:pass@127.0.0.1:9001",
        "http://127.0.0.1:9001/extra/path",
        "http://127.0.0.1:9001?q=1",
        "http://192.168.1.50:9001",
        "http://127.0.0.1",
    ] {
        assert!(
            validate_node_endpoint(bad, true).is_err(),
            "should reject {bad}"
        );
    }
}

#[tokio::test]
async fn three_node_cluster_upload_download_dedup_outage_and_restart() {
    let dir = TempDir::new().unwrap();
    let mut n1 = spawn_node(&dir, "node-1", "tok-1").await;
    let mut n2 = spawn_node(&dir, "node-2", "tok-2").await;
    let mut n3 = spawn_node(&dir, "node-3", "tok-3").await;

    let coord_cfg = coord_remote_config(&dir);
    let rt = CoordinatorRuntime::start(coord_cfg.clone(), true)
        .await
        .unwrap();
    let (c_tx, c_rx) = oneshot::channel();
    let (c_addr, c_handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), c_rx)
        .await
        .unwrap();

    let client = reqwest::Client::new();

    let upload = |data: Vec<u8>| {
        client
            .post(format!("http://{c_addr}/api/v1/files"))
            .bearer_auth("cluster-admin-token")
            .header("x-file-name", format!("{}.bin", uuid::Uuid::new_v4()))
            .body(data)
            .send()
    };
    assert!(!upload(vec![1]).await.unwrap().status().is_success());
    assert!(!coord_cfg.payload_dir.exists());
    for (query, header) in [("?replication_factor=2", "1"), ("", "6")] {
        let rejected = client
            .post(format!("http://{c_addr}/api/v1/files{query}"))
            .bearer_auth("cluster-admin-token")
            .header("x-file-name", "unsupported.bin")
            .header("x-replication-factor", header)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), 400);
    }
    // Enroll all 3 nodes.
    for (idx, n) in [&n1, &n2, &n3].iter().enumerate() {
        let resp = client
            .post(format!("http://{c_addr}/api/v1/nodes"))
            .bearer_auth("cluster-admin-token")
            .json(&EnrollNodeRequest {
                expected_node_id: n.node_id,
                display_name: format!("node-{}", idx + 1),
                endpoint_url: format!("http://{}", n.addr),
                outbound_credential_ref: n.token_path.to_string_lossy().to_string(),
                failure_domain: None,
            })
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::CREATED);
    }

    let summary: ClusterSummaryResponse = client
        .get(format!("http://{c_addr}/api/v1/cluster"))
        .bearer_auth("cluster-admin-token")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(summary.total_nodes, 3);
    assert_eq!(summary.eligible_nodes, 3);

    let results = futures_util::future::join_all(
        [vec![], vec![1], vec![2; 200], vec![2; 200]]
            .into_iter()
            .map(upload),
    )
    .await;
    for response in results {
        assert_eq!(response.unwrap().status(), reqwest::StatusCode::CREATED);
    }
    // Upload a file -> stored on remote nodes.
    let payload = vec![0x5Au8; 300];
    let up = client
        .post(format!("http://{c_addr}/api/v1/files"))
        .bearer_auth("cluster-admin-token")
        .header("x-file-name", "distributed.bin")
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(up.status(), reqwest::StatusCode::CREATED);
    let meta: FileMetadata = up.json().await.unwrap();

    // Download and verify exact bytes.
    let dl = client
        .get(format!(
            "http://{c_addr}/api/v1/files/{}/download",
            meta.file_id
        ))
        .bearer_auth("cluster-admin-token")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(dl.as_ref(), payload.as_slice());

    // Upload identical content -> deduplicates.
    let up2 = client
        .post(format!("http://{c_addr}/api/v1/files"))
        .bearer_auth("cluster-admin-token")
        .header("x-file-name", "distributed-dup.bin")
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(up2.status(), reqwest::StatusCode::CREATED);

    // Restart coordinator and verify persisted registrations & file availability.
    let _ = c_tx.send(());
    c_handle.await.unwrap().unwrap();

    let rt2 = CoordinatorRuntime::start(coord_cfg, true).await.unwrap();
    let (c_tx2, c_rx2) = oneshot::channel();
    let (c_addr2, c_handle2) = rt2
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), c_rx2)
        .await
        .unwrap();

    let nodes_after: NodeListResponse = client
        .get(format!("http://{c_addr2}/api/v1/nodes"))
        .bearer_auth("cluster-admin-token")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(nodes_after.nodes.len(), 3);
    assert!(
        nodes_after
            .nodes
            .iter()
            .all(|n| n.observed_health == NodeObservedHealth::Healthy)
    );

    let dl_after = client
        .get(format!(
            "http://{c_addr2}/api/v1/files/{}/download",
            meta.file_id
        ))
        .bearer_auth("cluster-admin-token")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(dl_after.as_ref(), payload.as_slice());

    // A damaged physical object must fail both retrieval and deduplication.
    let target = dir.path().join("coord-state/metadata.db");
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(target)
            .read_only(true),
    )
    .await
    .unwrap();
    let (owner,generation):(String,String)=sqlx::query_as("SELECT r.node_id,r.generation_id FROM chunk_replicas r JOIN file_chunks f ON f.generation_id=r.generation_id WHERE f.file_id=? LIMIT 1")
        .bind(meta.file_id.to_string()).fetch_one(&db).await.unwrap();
    db.close().await;
    let node = [&n1, &n2, &n3]
        .into_iter()
        .find(|n| n.node_id.to_string() == owner)
        .unwrap();
    let path = node
        .cfg
        .storage_root
        .join("payloads")
        .join(&generation[..2])
        .join(format!("{generation}.devchunk"));
    let mut damaged = fs::read(&path).unwrap();
    damaged[0] ^= 1;
    fs::write(path, damaged).unwrap();
    let read = client
        .get(format!(
            "http://{c_addr2}/api/v1/files/{}/download",
            meta.file_id
        ))
        .bearer_auth("cluster-admin-token")
        .send()
        .await;
    if let Ok(response) = read {
        assert!(!response.status().is_success() || response.bytes().await.is_err());
    }
    let rejected = client
        .post(format!("http://{c_addr2}/api/v1/files"))
        .bearer_auth("cluster-admin-token")
        .header("x-file-name", "damaged.bin")
        .body(payload)
        .send()
        .await
        .unwrap();
    assert!(!rejected.status().is_success());
    // Clean shutdown.
    let _ = c_tx2.send(());
    c_handle2.await.unwrap().unwrap();
    for n in [&mut n1, &mut n2, &mut n3] {
        if let Some(tx) = n.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(h) = n.handle.take() {
            h.await.unwrap().unwrap();
        }
        let _ = &n.cfg;
    }
}

#[tokio::test]
async fn phase_three_upgrade_keeps_local_identity_and_rejects_mode_switch() {
    let dir = TempDir::new().unwrap();
    let cfg = CoordinatorConfig::development_defaults(
        dir.path().join("state"),
        dir.path().join("payloads"),
    );
    fs::create_dir_all(&cfg.state_dir).unwrap();
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(cfg.state_dir.join("metadata.db"))
            .create_if_missing(true),
    )
    .await
    .unwrap();
    let mut old = sqlx::migrate!("./migrations");
    old.migrations.to_mut().truncate(1);
    old.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO cluster_settings VALUES(1,'legacy',?,'development_plaintext_v1','t','t')",
    )
    .bind(i64::try_from(cfg.chunk_size_bytes).unwrap())
    .execute(&pool)
    .await
    .unwrap();
    use meshdrive_core::{
        ByteCount, ChunkGenerationId, ChunkId, FileId, hash_payload, hash_plaintext_chunk,
    };
    use meshdrive_storage::{LocalPayloadStore, encode_dev_payload};
    let file = FileId::new();
    let chunk = ChunkId::new().to_string();
    let generation = ChunkGenerationId::new();
    let data = b"old";
    let encoded = encode_dev_payload(data);
    let physical = hash_payload(&encoded);
    let digest = hash_plaintext_chunk(data).to_string();
    let size = ByteCount::new(encoded.len() as u64);
    let store =
        LocalPayloadStore::open_development(&cfg.payload_dir, ByteCount::new(4096)).unwrap();
    store
        .put_immutable(generation, size, physical, std::io::Cursor::new(encoded))
        .unwrap();
    sqlx::query("INSERT INTO files VALUES(?, 'legacy.bin',3,?,?,1,'COMMITTED','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z',NULL)")
        .bind(file.to_string()).bind(&digest).bind(i64::try_from(cfg.chunk_size_bytes).unwrap()).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO chunks(chunk_id,plaintext_digest,plaintext_length,active_generation_id,state,created_at,updated_at) VALUES(?,?,3,?,'ACTIVE','t','t')")
        .bind(&chunk).bind(&digest).bind(generation.to_string()).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO chunk_generations VALUES(?,?,'development_plaintext_v1',?,?,'ACTIVE','t')",
    )
    .bind(generation.to_string())
    .bind(&chunk)
    .bind(physical.to_string())
    .bind(size.to_sqlite_i64().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO file_chunks VALUES(?,0,?,?,0,3)")
        .bind(file.to_string())
        .bind(&chunk)
        .bind(generation.to_string())
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let rt = CoordinatorRuntime::start(cfg.clone(), false).await.unwrap();
    let row: (String, String) =
        sqlx::query_as("SELECT cluster_id, storage_mode FROM cluster_settings")
            .fetch_one(rt.repo().pool())
            .await
            .unwrap();
    assert_eq!(row, ("legacy".into(), "local_development".into()));
    use futures_util::StreamExt;
    let (_, mut stream) = rt.services().stream_download(file).await.unwrap();
    assert_eq!(&stream.next().await.unwrap().unwrap()[..], data);
    assert!(stream.next().await.is_none());
    drop(stream);
    drop(rt);
    let mut remote = cfg;
    remote.storage_mode = StorageMode::RemoteCluster;
    assert!(matches!(
        CoordinatorRuntime::start(remote, false).await,
        Err(CoordinatorError::Conflict(_))
    ));
}

#[tokio::test]
async fn health_threshold_recovery_staleness_and_credential_scope() {
    let dir = TempDir::new().unwrap();
    let mut n = spawn_node(&dir, "one", "unique").await;
    let rt = CoordinatorRuntime::start(coord_remote_config(&dir), true)
        .await
        .unwrap();
    let s = rt.services();
    let mut req = EnrollNodeRequest {
        expected_node_id: n.node_id,
        display_name: "one".into(),
        endpoint_url: format!("http://{}", n.addr),
        outbound_credential_ref: "/etc/passwd".into(),
        failure_domain: None,
    };
    assert!(s.enroll_node(req.clone()).await.is_err());
    req.outbound_credential_ref = n.token_path.to_string_lossy().into_owned();
    s.enroll_node(req.clone()).await.unwrap();
    assert!(s.enroll_node(req.clone()).await.is_err());
    req.endpoint_url = "http://127.0.0.1:1".into();
    assert!(matches!(
        s.enroll_node(req).await,
        Err(CoordinatorError::Conflict(_))
    ));
    sqlx::query("UPDATE node_health SET observed_at='2000-01-01T00:00:00Z'")
        .execute(rt.repo().pool())
        .await
        .unwrap();
    assert_eq!(s.cluster_summary().await.unwrap().eligible_nodes, 0);
    n.shutdown_tx.take().unwrap().send(()).unwrap();
    n.handle.take().unwrap().await.unwrap().unwrap();
    for expected in [NodeObservedHealth::Unreachable, NodeObservedHealth::Offline] {
        s.poll_nodes_once().await.unwrap();
        assert_eq!(
            s.get_node(n.node_id).await.unwrap().observed_health,
            expected
        );
    }
    let (tx, rx) = oneshot::channel();
    n.cfg.quota_bytes = 123456;
    let (_, handle) = NodeRuntime::start(n.cfg)
        .await
        .unwrap()
        .serve_until(n.addr, rx)
        .await
        .unwrap();
    s.poll_nodes_once().await.unwrap();
    assert_eq!(s.cluster_summary().await.unwrap().eligible_nodes, 1);
    assert_eq!(
        s.get_node(n.node_id)
            .await
            .unwrap()
            .configured_quota_bytes
            .as_u64(),
        123456
    );
    tx.send(()).unwrap();
    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn remote_faults_fail_closed_and_timeout_reconciles_only_matching_evidence() {
    use axum::{
        Json, Router,
        response::Redirect,
        routing::{get, put},
    };
    use meshdrive_coordinator::cluster::RemoteNodeClient;
    use meshdrive_core::{ByteCount, ChunkGenerationId, hash_payload};
    use meshdrive_protocol::{NodePayloadVerificationStatus, PayloadVerificationResponse};
    use std::time::Duration;
    let id = ChunkGenerationId::new();
    let digest = hash_payload(b"abc");
    let length = ByteCount::new(3);
    let header = "x-meshdrive-payload-digest";
    let router = Router::new()
        .route(
            "/redirect/internal/v1/identity",
            get(|| async { Redirect::temporary("/should-never-visit") }),
        )
        .route(
            "/version/internal/v1/identity",
            get(|| async {
                Json(meshdrive_protocol::NodeIdentityResponse {
                    node_id: meshdrive_core::NodeId::new(),
                    node_name: "old".into(),
                    protocol_version: 999,
                    supported_payload_formats: vec!["development_plaintext_v1".into()],
                })
            }),
        )
        .route("/bad/internal/v1/identity", get(|| async { "invalid" }))
        .route(
            "/corrupt/internal/v1/chunks/{id}",
            get(move || async move { ([(header, digest.to_string())], "abd") }),
        )
        .route(
            "/header/internal/v1/chunks/{id}",
            get(|| async { ([("x-meshdrive-payload-digest", "invalid")], "abc") }),
        )
        .route(
            "/large/internal/v1/chunks/{id}",
            get(move || async move { ([(header, digest.to_string())], "abcd") }),
        )
        .route(
            "/internal/v1/chunks/{id}",
            put(|| async { std::future::pending::<()>().await }),
        )
        .route(
            "/internal/v1/chunks/{id}/verify",
            axum::routing::post(move || async move {
                Json(PayloadVerificationResponse {
                    generation_id: id,
                    status: NodePayloadVerificationStatus::Valid,
                    observed_length: Some(length),
                    observed_digest: Some(digest),
                    message: String::new(),
                })
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = RemoteNodeClient::new(Duration::from_millis(300), 3).unwrap();
    let token = SecretString::new("test");
    for path in ["bad", "redirect", "version"] {
        assert!(
            client
                .get_identity(&format!("{url}/{path}"), &token)
                .await
                .is_err()
        );
    }
    for path in ["corrupt", "header", "large"] {
        assert!(
            client
                .get_chunk(&format!("{url}/{path}"), &token, id, length, digest)
                .await
                .is_err()
        );
    }
    assert!(
        client
            .verify_chunk(&url, &token, ChunkGenerationId::new(), length, digest)
            .await
            .is_err()
    );
    assert!(
        !client
            .put_chunk(
                &url,
                &token,
                id,
                length,
                digest,
                bytes::Bytes::from_static(b"abc")
            )
            .await
            .unwrap()
    );
    handle.abort();
}

#[tokio::test]
async fn cancelled_driver_closes_admission_and_retains_singleton_during_work() {
    let dir = TempDir::new().unwrap();
    let cfg = coord_remote_config(&dir);
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let tracker = rt.tracker().clone();
    let guard = tracker.try_enter().unwrap();
    let (_tx, rx) = oneshot::channel();
    let (_, driver) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();
    driver.abort();
    assert!(driver.await.unwrap_err().is_cancelled());
    assert!(tracker.try_enter().is_err());
    assert!(CoordinatorRuntime::start(cfg.clone(), true).await.is_err());
    drop(guard);
    tracker.shutdown_and_release().await;
    CoordinatorRuntime::start(cfg, true).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admission_and_shutdown_are_serialized() {
    use meshdrive_coordinator::lock::LifecycleController;
    for _ in 0..32 {
        let tracker = LifecycleController::new_for_tests();
        let contender = tracker.clone();
        let task = tokio::spawn(async move { contender.try_enter() });
        tracker.close_admission();
        let admitted = task.await.unwrap().ok();
        assert_eq!(tracker.active_count(), usize::from(admitted.is_some()));
        assert!(tracker.try_enter().is_err());
        drop(admitted);
        tracker.shutdown_and_release().await;
        assert_eq!(tracker.active_count(), 0);
    }
}

#[tokio::test]
async fn unavailable_owner_and_invalid_receipt_cannot_commit() {
    let dir = TempDir::new().unwrap();
    let mut n = spawn_node(&dir, "sole", "unique-token").await;
    let rt = CoordinatorRuntime::start(coord_remote_config(&dir), true)
        .await
        .unwrap();
    rt.services()
        .enroll_node(EnrollNodeRequest {
            expected_node_id: n.node_id,
            display_name: "sole".into(),
            endpoint_url: format!("http://{}", n.addr),
            outbound_credential_ref: n.token_path.to_string_lossy().into_owned(),
            failure_domain: None,
        })
        .await
        .unwrap();
    let body = || {
        futures_util::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from_static(
            b"shared",
        ))])
    };
    rt.services()
        .ingest_upload("original", None, None, None, body())
        .await
        .unwrap();
    let pool = rt.repo().pool();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE chunk_replicas SET placement_state='UNCERTAIN'")
        .execute(&mut *tx)
        .await
        .unwrap();
    let failure=sqlx::query("INSERT INTO file_chunks SELECT file_id,1,chunk_id,generation_id,6,plaintext_length FROM file_chunks")
        .execute(&mut *tx).await.unwrap_err();
    assert!(
        failure
            .to_string()
            .contains("missing or inconsistent remote placement")
    );
    tx.rollback().await.unwrap();

    n.shutdown_tx.take().unwrap().send(()).unwrap();
    n.handle.take().unwrap().await.unwrap().unwrap();
    let error = rt
        .services()
        .ingest_upload("unavailable", None, None, None, body())
        .await
        .unwrap_err();
    assert_eq!(error.to_http_parts().0, 503);
    // Reuse the endpoint and even its credential with a different UUID.
    let mut replacement = n.cfg.clone();
    replacement.state_dir = dir.path().join("replacement-state");
    replacement.storage_root = dir.path().join("replacement-root");
    let (tx, rx) = oneshot::channel();
    let (_, driver) = NodeRuntime::start(replacement)
        .await
        .unwrap()
        .serve_until(n.addr, rx)
        .await
        .unwrap();
    let fresh =
        futures_util::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"fresh"))]);
    assert!(
        rt.services()
            .ingest_upload("wrong-owner", None, None, None, fresh)
            .await
            .is_err()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM files")
            .fetch_one(pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM chunk_replicas WHERE placement_state='UNCERTAIN'"
        )
        .fetch_one(pool)
        .await
        .unwrap(),
        1
    );
    tx.send(()).unwrap();
    driver.await.unwrap().unwrap();
}

#[test]
fn coordinator_rejects_public_or_aliased_secrets() {
    use meshdrive_coordinator::auth::AdminCredential;
    use meshdrive_coordinator::cluster::load_outbound_credential;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("admin.token");
    let (admin, _) = AdminCredential::init_or_load(dir.path(), None).unwrap();
    assert_eq!(format!("{admin:?}"), "AdminCredential([REDACTED])");
    let alias = dir.path().join("alias");
    symlink(&path, &alias).unwrap();
    assert!(load_outbound_credential(alias.to_str().unwrap()).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(AdminCredential::init_or_load(dir.path(), None).is_err());
    assert!(load_outbound_credential(path.to_str().unwrap()).is_err());
}

#[tokio::test]
async fn incomplete_receipt_is_reconciled_but_contradictory_receipt_fails() {
    use axum::{
        Json, Router,
        routing::{post, put},
    };
    use meshdrive_coordinator::cluster::RemoteNodeClient;
    use meshdrive_core::{ByteCount, ChunkGenerationId, hash_payload};
    use meshdrive_protocol::{
        NodePayloadVerificationStatus, PayloadVerificationResponse, PayloadWriteResponse,
    };
    let id = ChunkGenerationId::new();
    let digest = hash_payload(b"abc");
    let length = ByteCount::new(3);
    let router = Router::new()
        .route(
            "/internal/v1/chunks/{id}",
            put(|| async { (axum::http::StatusCode::CREATED, "{") }),
        )
        .route(
            "/invalid/internal/v1/chunks/{id}",
            put(move || async move {
                Json(PayloadWriteResponse {
                    generation_id: id,
                    payload_length: length,
                    payload_digest: digest,
                    created: true,
                })
            }),
        )
        .route(
            "/internal/v1/chunks/{id}/verify",
            post(move || async move {
                Json(PayloadVerificationResponse {
                    generation_id: id,
                    status: NodePayloadVerificationStatus::Valid,
                    observed_length: Some(length),
                    observed_digest: Some(digest),
                    message: String::new(),
                })
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = RemoteNodeClient::new(std::time::Duration::from_secs(2), 3).unwrap();
    let token = SecretString::new("test");
    let data = bytes::Bytes::from_static(b"abc");
    assert!(
        !client
            .put_chunk(&url, &token, id, length, digest, data.clone())
            .await
            .unwrap()
    );
    assert!(matches!(
        client
            .put_chunk(&format!("{url}/invalid"), &token, id, length, digest, data)
            .await,
        Err(CoordinatorError::IntegrityFailure(_))
    ));
    handle.abort();
}

#[tokio::test]
async fn singleton_is_retained_until_sqlite_pool_finishes_closing() {
    let dir = TempDir::new().unwrap();
    let cfg = coord_remote_config(&dir);
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let pool = rt.repo().pool().clone();
    let connection = pool.acquire().await.unwrap();
    let (tx, rx) = oneshot::channel();
    let (_, driver) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();
    tx.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), pool.close_event())
        .await
        .unwrap();
    assert!(CoordinatorRuntime::start(cfg.clone(), true).await.is_err());
    drop(connection);
    driver.await.unwrap().unwrap();
    CoordinatorRuntime::start(cfg, true).await.unwrap();
}

async fn enroll(rt: &CoordinatorRuntime, n: &TestNode, name: &str) {
    rt.services()
        .enroll_node(EnrollNodeRequest {
            expected_node_id: n.node_id,
            display_name: name.into(),
            endpoint_url: format!(
                "{}://{}",
                if n.cfg.development_mode {
                    "http"
                } else {
                    "https"
                },
                n.addr
            ),
            outbound_credential_ref: n.token_path.to_string_lossy().into_owned(),
            failure_domain: Some("host".into()),
        })
        .await
        .unwrap();
}
fn body5(
    data: &[u8],
) -> impl futures_util::Stream<Item = Result<bytes::Bytes, std::io::Error>> + use<> {
    futures_util::stream::iter([Ok(bytes::Bytes::copy_from_slice(data))])
}
async fn read5(
    rt: &CoordinatorRuntime,
    id: meshdrive_core::FileId,
) -> Result<Vec<u8>, CoordinatorError> {
    use futures_util::StreamExt;
    let (_, mut stream) = rt.services().stream_download(id).await?;
    let mut out = vec![];
    while let Some(frame) = stream.next().await {
        out.extend_from_slice(&frame?);
    }
    Ok(out)
}

#[tokio::test]
async fn phase_four_real_payload_migration_and_concurrent_extension() {
    let dir = TempDir::new().unwrap();
    let mut cfg = coord_remote_config(&dir);
    cfg.default_replication_factor = None;
    let n = spawn_node(&dir, "original", "legacy-secret").await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(cfg.state_dir.join("metadata.db"))
            .create_if_missing(true),
    )
    .await
    .unwrap();
    let mut old = sqlx::migrate!("./migrations");
    old.migrations.to_mut().truncate(3);
    old.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO cluster_settings VALUES(1,'legacy',?,'development_plaintext_v1','t','t','remote_cluster')",
    )
    .bind(i64::try_from(cfg.chunk_size_bytes).unwrap())
    .execute(&pool)
    .await
    .unwrap();
    use meshdrive_core::{
        ByteCount, ChunkGenerationId, ChunkId, FileId, hash_payload, hash_plaintext_chunk,
    };
    use meshdrive_storage::{LocalPayloadStore, encode_dev_payload};
    let file = FileId::new();
    let chunk = ChunkId::new().to_string();
    let generation = ChunkGenerationId::new();
    let data = b"old";
    let encoded = encode_dev_payload(data);
    let physical = hash_payload(&encoded);
    let digest = hash_plaintext_chunk(data).to_string();
    let size = ByteCount::new(encoded.len() as u64);
    let store =
        LocalPayloadStore::open_development(&n.cfg.storage_root, ByteCount::new(4096)).unwrap();
    store
        .put_immutable(generation, size, physical, std::io::Cursor::new(encoded))
        .unwrap();
    sqlx::query("INSERT INTO files VALUES(?, 'legacy.bin',3,?,?,1,'COMMITTED','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z',NULL)")
        .bind(file.to_string()).bind(&digest).bind(i64::try_from(cfg.chunk_size_bytes).unwrap()).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO chunks(chunk_id,plaintext_digest,plaintext_length,active_generation_id,state,created_at,updated_at) VALUES(?,?,3,?,'ACTIVE','t','t')")
        .bind(&chunk).bind(&digest).bind(generation.to_string()).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO chunk_generations VALUES(?,?,'development_plaintext_v1',?,?,'ACTIVE','t')",
    )
    .bind(generation.to_string())
    .bind(&chunk)
    .bind(physical.to_string())
    .bind(size.to_sqlite_i64().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO storage_nodes VALUES(?,'original',?,?,'ACTIVE',1,10485760,'host','t','t')",
    )
    .bind(n.node_id.to_string())
    .bind(format!("http://{}", n.addr))
    .bind(n.token_path.to_string_lossy().into_owned())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO node_health VALUES(?,'HEALTHY',?,NULL,0,?,100000,NULL)")
        .bind(n.node_id.to_string())
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(size.to_sqlite_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO chunk_replicas VALUES(?,?,'CONFIRMED',?,?,'t','t','t')")
        .bind(generation.to_string())
        .bind(n.node_id.to_string())
        .bind(size.to_sqlite_i64().unwrap())
        .bind(physical.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO file_chunks VALUES(?,0,?,?,0,3)")
        .bind(file.to_string())
        .bind(&chunk)
        .bind(generation.to_string())
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query("UPDATE chunk_replicas SET expected_payload_length=1")
        .execute(&pool)
        .await
        .unwrap();
    assert!(sqlx::migrate!("./migrations").run(&pool).await.is_err());
    sqlx::query("UPDATE chunk_replicas SET expected_payload_length=?")
        .bind(size.to_sqlite_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    // A Phase 4 crash can leave an unreferenced generation in flight.
    let orphan = ChunkGenerationId::new();
    sqlx::query("INSERT INTO chunk_generations VALUES(?,?,'development_plaintext_v1',NULL,NULL,'CREATING','t')").bind(orphan.to_string()).bind(&chunk).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO chunk_replicas VALUES(?,?,'WRITING',?,?,NULL,'t','t')")
        .bind(orphan.to_string())
        .bind(n.node_id.to_string())
        .bind(size.to_sqlite_i64().unwrap())
        .bind(physical.to_string())
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let pending:(String,i64)=sqlx::query_as("SELECT placement_state,allocatable_bytes FROM chunk_replicas JOIN node_health USING(node_id) WHERE generation_id=?").bind(orphan.to_string()).fetch_one(rt.repo().pool()).await.unwrap();
    assert_eq!(pending, ("UNCERTAIN".into(), 0));
    let svc = rt.services();
    assert_eq!(svc.default_rf(), 2);
    assert_eq!(svc.cluster_summary().await.unwrap().replication.unknown, 1);
    assert_eq!(read5(&rt, file).await.unwrap(), data);
    assert_eq!(svc.verify_file(file).await.unwrap().replicas.required, 1);
    assert!(
        svc.ingest_upload("short", None, None, None, body5(data))
            .await
            .is_err()
    );
    let b = spawn_node(&dir, "second", "second-secret").await;
    let d = spawn_node(&dir, "third", "third-secret").await;
    enroll(&rt, &b, "second").await;
    enroll(&rt, &d, "third").await;
    let (x, y, z) = tokio::join!(
        svc.ingest_upload("two", None, None, None, body5(data)),
        svc.ingest_with_rf(Some(3), "three", None, None, None, body5(data)),
        svc.ingest_upload("two-again", None, None, None, body5(data))
    );
    let two = x.unwrap().0;
    assert_eq!(two.effective_replication_factor, 2);
    assert_eq!(z.unwrap().0.effective_replication_factor, 2);
    let three = y.unwrap().0;
    assert_eq!(three.effective_replication_factor, 3);
    assert_eq!(
        svc.ingest_with_rf(Some(1), "one", None, None, None, body5(data))
            .await
            .unwrap()
            .0
            .effective_replication_factor,
        1
    );
    let pool = rt.repo().pool();
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT generation_id,node_id FROM durable_replicas")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.contains(&(generation.to_string(), n.node_id.to_string())));
    for node in [&n, &b, &d] {
        let layout = meshdrive_storage::StorageLayout::open(
            &node.cfg.storage_root,
            meshdrive_storage::StorageNamespace::Development,
        )
        .unwrap();
        assert_eq!(
            fs::read(layout.payload_path(generation)).unwrap(),
            encode_dev_payload(data)
        );
    }
    assert_eq!(
        svc.cluster_summary()
            .await
            .unwrap()
            .replication
            .reduced_domain_diversity,
        1
    );
    sqlx::query("UPDATE chunk_replicas SET placement_state='UNCERTAIN' WHERE node_id=?")
        .bind(d.node_id.to_string())
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        svc.cluster_summary()
            .await
            .unwrap()
            .replication
            .under_replicated,
        1
    );
    assert_eq!(read5(&rt, three.file_id).await.unwrap(), data);
    assert_eq!(read5(&rt, file).await.unwrap(), data);
    drop(rt);
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    assert_eq!(read5(&rt, two.file_id).await.unwrap(), data);
    assert_eq!(
        rt.services()
            .verify_file(file)
            .await
            .unwrap()
            .replicas
            .required,
        1
    );
}

#[tokio::test]
async fn replicated_multichunk_fallback_and_exhaustion() {
    use meshdrive_storage::{StorageLayout, StorageNamespace};
    let dir = TempDir::new().unwrap();
    let mut cfg = coord_remote_config(&dir);
    cfg.default_replication_factor = None;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let a = spawn_node(&dir, "a", "a-secret").await;
    let b = spawn_node(&dir, "b", "b-secret").await;
    enroll(&rt, &a, "a").await;
    enroll(&rt, &b, "b").await;
    let svc = rt.services();
    let empty = svc
        .ingest_upload("empty", None, None, None, body5(&[]))
        .await
        .unwrap()
        .0;
    assert_eq!(empty.effective_replication_factor, 2);
    assert!(read5(&rt, empty.file_id).await.unwrap().is_empty());
    let input: Vec<u8> = (0..=255).collect();
    let (first, second) = tokio::join!(
        svc.ingest_upload("one", Some("retry"), None, None, body5(&input)),
        svc.ingest_upload("two", None, None, None, body5(&input))
    );
    let id = first.unwrap().0.file_id;
    assert_eq!(read5(&rt, second.unwrap().0.file_id).await.unwrap(), input);
    let (retry, created) = svc
        .ingest_upload("one", Some("retry"), None, None, body5(&input))
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(retry.file_id, id);
    assert!(
        svc.ingest_with_rf(Some(1), "one", Some("retry"), None, None, body5(&input))
            .await
            .is_err()
    );
    let pool = rt.repo().pool();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT generation_id,node_id FROM durable_replicas ORDER BY generation_id,node_id",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 4);
    let paths: Vec<_> = rows
        .iter()
        .map(|(g, n)| {
            let node = if n == &a.node_id.to_string() { &a } else { &b };
            StorageLayout::open(&node.cfg.storage_root, StorageNamespace::Development)
                .unwrap()
                .payload_path(g.parse().unwrap())
        })
        .collect();
    let saved = paths[0].with_extension("offline");
    fs::rename(&paths[0], &saved).unwrap();
    fs::write(&paths[3], b"corrupt").unwrap();
    assert_eq!(read5(&rt, id).await.unwrap(), input);
    let report = svc.verify_file(id).await.unwrap();
    assert_eq!(report.verified_chunks, 2);
    assert_eq!(report.replicas.missing, 1);
    assert_eq!(report.replicas.corrupt, 1);
    assert_eq!(report.replicas.below_requirement, 2);
    fs::rename(saved, &paths[0]).unwrap();
    for path in &paths {
        fs::write(path, b"corrupt").unwrap();
    }
    assert!(read5(&rt, id).await.is_err());
    assert_eq!(svc.verify_file(id).await.unwrap().replicas.corrupt, 4);
}

// Substitute a controlled HTTP endpoint for one enrolled owner only. Keep the
// surviving owner real so a successful reconstruction must use its payload.
#[tokio::test]
async fn fallback_rejects_invalid_responses_and_times_out() {
    use axum::{Router, response::IntoResponse, routing::get};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let dir = TempDir::new().unwrap();
    let mut cfg = coord_remote_config(&dir);
    cfg.default_replication_factor = None;
    cfg.remote_request_timeout_secs = 1;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let a = spawn_node(&dir, "a", "secret-a").await;
    let b = spawn_node(&dir, "b", "secret-b").await;
    enroll(&rt, &a, "a").await;
    enroll(&rt, &b, "b").await;
    let input = b"original";
    let id = rt
        .services()
        .ingest_upload("file", None, None, None, body5(input))
        .await
        .unwrap()
        .0
        .file_id;
    let pool = rt.repo().pool();
    let owner = a.node_id.min(b.node_id).to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    sqlx::query("UPDATE storage_nodes SET endpoint_url=? WHERE node_id=?")
        .bind(&url)
        .bind(&owner)
        .execute(pool)
        .await
        .unwrap();
    let mode = Arc::new(AtomicUsize::new(0));
    let fault = mode.clone();
    let pinned = owner.clone();
    let router = Router::new().route(
        "/internal/v1/chunks/{id}",
        get(move || {
            let n = fault.load(Ordering::SeqCst);
            let h = pinned.clone();
            async move {
                if n == 0 {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                }
                let digest =
                    meshdrive_core::hash_payload(&meshdrive_storage::encode_dev_payload(input))
                        .to_string();
                let mut response = (
                    [
                        (
                            "x-meshdrive-node-id",
                            if n == 1 { "wrong".to_owned() } else { h },
                        ),
                        (
                            "x-meshdrive-payload-digest",
                            if n == 2 { "invalid".into() } else { digest },
                        ),
                    ],
                    "partial",
                )
                    .into_response();
                if n == 4 {
                    *response.status_mut() = axum::http::StatusCode::UNAUTHORIZED;
                }
                response
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    for (n, expected) in [
        "TIMEOUT",
        "IDENTITY",
        "INVALID",
        "INVALID",
        "AUTH",
        "UNREACHABLE",
    ]
    .into_iter()
    .enumerate()
    {
        if n == 5 {
            server.abort();
            tokio::task::yield_now().await;
        }
        mode.store(n, Ordering::SeqCst);
        sqlx::query("UPDATE chunk_replicas SET observation='VALID'")
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(read5(&rt, id).await.unwrap(), input);
        let seen: String =
            sqlx::query_scalar("SELECT observation FROM chunk_replicas WHERE node_id=?")
                .bind(&owner)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(seen, expected);
    }
    sqlx::query("UPDATE storage_nodes SET operational_intent='DRAINING'")
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(read5(&rt, id).await.unwrap(), input);
    sqlx::query("UPDATE storage_nodes SET endpoint_url='http://127.0.0.1:1' WHERE node_id!=?")
        .bind(&owner)
        .execute(pool)
        .await
        .unwrap();
    assert!(read5(&rt, id).await.is_err());
    let report = rt.services().verify_file(id).await.unwrap();
    assert_eq!(report.replicas.unreachable, 2);
    assert_eq!(
        report.status,
        meshdrive_protocol::VerificationStatus::Unavailable
    );
}

#[tokio::test]
async fn partial_publication_requires_replacement_or_fails_without_manifest() {
    let dir = TempDir::new().unwrap();
    let mut cfg = coord_remote_config(&dir);
    cfg.default_replication_factor = None;
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let a = spawn_node(&dir, "a", "a-secret").await;
    let b = spawn_node(&dir, "b", "b-secret").await;
    enroll(&rt, &a, "a").await;
    enroll(&rt, &b, "b").await;
    let pool = rt.repo().pool();
    // Refused connection. The replacement must be a different registered node.
    sqlx::query("UPDATE storage_nodes SET endpoint_url='http://127.0.0.1:1' WHERE node_id=?")
        .bind(a.node_id.to_string())
        .execute(pool)
        .await
        .unwrap();
    let svc = rt.services();
    assert!(
        svc.ingest_upload("fail", None, None, None, body5(b"first"))
            .await
            .is_err()
    );
    let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM files),sum(placement_state='CONFIRMED'),sum(placement_state='UNCERTAIN') FROM chunk_replicas").fetch_one(pool).await.unwrap();
    assert_eq!(counts, (0, 1, 1));
    let c = spawn_node(&dir, "c", "c-secret").await;
    enroll(&rt, &c, "c").await;
    sqlx::query("UPDATE node_health SET allocatable_bytes=400 WHERE node_id!=?")
        .bind(a.node_id.to_string())
        .execute(pool)
        .await
        .unwrap();
    let id = svc
        .ingest_upload("succeed", None, None, None, body5(b"second"))
        .await
        .unwrap()
        .0
        .file_id;
    assert_eq!(read5(&rt, id).await.unwrap(), b"second");
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM capacity_reservations WHERE state='UNCERTAIN'"
        )
        .fetch_one(pool)
        .await
        .unwrap(),
        2
    );
    drop(rt);
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    assert_eq!(read5(&rt, id).await.unwrap(), b"second");
    assert!(
        rt.services()
            .cluster_summary()
            .await
            .unwrap()
            .replication
            .uncertain_bytes
            > 0
    );
}

#[tokio::test]
async fn cancel_after_both_receipts_before_manifest_commit() {
    use futures_util::StreamExt;
    let dir = TempDir::new().unwrap();
    let mut cfg = coord_remote_config(&dir);
    cfg.default_replication_factor = None;
    let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
    let a = spawn_node(&dir, "a", "a-secret").await;
    let b = spawn_node(&dir, "b", "b-secret").await;
    enroll(&rt, &a, "a").await;
    enroll(&rt, &b, "b").await;
    let svc = rt.services().clone();
    let (done, rx) = oneshot::channel();
    let upload = tokio::spawn(async move {
        let stream = body5(&[1; 128]).chain(futures_util::stream::once(async move {
            let _ = done.send(());
            std::future::pending().await
        }));
        svc.ingest_upload("cancel", None, None, None, Box::pin(stream))
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), rx)
        .await
        .unwrap()
        .unwrap();
    upload.abort();
    assert!(upload.await.is_err());
    let pool = rt.repo().pool();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sqlx::query_scalar::<_, i64>("SELECT count(*) FROM uploads WHERE state='ABORTED'")
            .fetch_one(pool)
            .await
            .unwrap()
            == 0
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(sqlx::query_as::<_,(i64,i64,i64)>("SELECT (SELECT count(*) FROM files),(SELECT count(*) FROM durable_replicas),(SELECT count(*) FROM upload_evidence)").fetch_one(pool).await.unwrap(),(0,2,0));
    let id = rt
        .services()
        .ingest_upload("retry", None, None, None, body5(&[1; 128]))
        .await
        .unwrap()
        .0
        .file_id;
    assert_eq!(read5(&rt, id).await.unwrap(), [1; 128]);
}

#[tokio::test]
async fn replicated_lost_receipt_wrong_receipt_and_cancelled_put() {
    proxy_publication(false, FaultStage::Upload).await;
}
#[tokio::test]
async fn encrypted_lost_receipt_and_cancelled_publication() {
    proxy_publication(true, FaultStage::Upload).await;
}
#[tokio::test]
async fn recovery_restart_after_publication_before_acknowledgment() {
    proxy_publication(true, FaultStage::Repair).await;
}
#[tokio::test]
async fn recovery_shutdown_during_authenticated_scrub() {
    proxy_publication(true, FaultStage::Scrub).await;
}
#[derive(Clone, Copy, PartialEq)]
enum FaultStage {
    Upload,
    Repair,
    Scrub,
}
async fn proxy_publication(secure: bool, stage: FaultStage) {
    let recovery = stage == FaultStage::Repair;
    use axum::{
        Router,
        body::Bytes,
        http::{HeaderMap, Method, Uri},
        response::IntoResponse,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let dir = TempDir::new().unwrap();
    let mut cfg = if secure {
        secure_config(&dir)
    } else {
        coord_remote_config(&dir)
    };
    cfg.default_replication_factor = None;
    if recovery {
        cfg.recovery.interval = 1;
        cfg.recovery.retry = 1;
        cfg.remote_request_timeout_secs = 10;
    }
    if stage == FaultStage::Scrub {
        cfg.recovery.scrub_interval = 1;
        cfg.remote_request_timeout_secs = 20;
    }
    let proxy_tls = meshdrive_protocol::tls::Server::load(cfg.tls.as_ref()).unwrap();
    let scheme = if secure { "https" } else { "http" };
    let mut client = reqwest::Client::builder().no_proxy();
    if secure {
        client = client.tls_built_in_root_certs(false).add_root_certificate(
            reqwest::Certificate::from_pem(&fs::read(dir.path().join("ca.pem")).unwrap()).unwrap(),
        );
    }
    let client = client.build().unwrap();
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let node = async |name: &str| {
        if secure {
            secure_node(
                &dir,
                name,
                issue(&dir, name, "IP:127.0.0.1", "serverAuth", "2"),
            )
            .await
        } else {
            spawn_node(&dir, name, &format!("{name}-secret")).await
        }
    };
    let a = node("a").await;
    let b = node("b").await;
    enroll(&rt, &a, "a").await;
    enroll(&rt, &b, "b").await;
    let pool = rt.repo().pool();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    sqlx::query("UPDATE storage_nodes SET endpoint_url=? WHERE node_id=?")
        .bind(format!("{scheme}://{}", listener.local_addr().unwrap()))
        .bind(a.node_id.to_string())
        .execute(pool)
        .await
        .unwrap();
    let mode = Arc::new(AtomicUsize::new(0));
    let fault = mode.clone();
    let published = Arc::new(tokio::sync::Notify::new());
    let signal = published.clone();
    let upstream = a.addr;
    let router = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let signal = signal.clone();
            let client = client.clone();
            let n = fault.load(Ordering::SeqCst);
            async move {
                if n == 4 && method == Method::POST && uri.path().ends_with("/verify") {
                    signal.notify_one();
                    return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                if n == 3 && method == Method::GET && uri.path().contains("/chunks/") {
                    signal.notify_one();
                    std::future::pending::<()>().await;
                }
                let response = client
                    .request(method.clone(), format!("{scheme}://{upstream}{uri}"))
                    .headers(headers)
                    .body(body)
                    .send()
                    .await
                    .unwrap();
                let status = response.status();
                let mut h = response.headers().clone();
                h.remove("content-length");
                let mut data = response.bytes().await.unwrap();
                if method == Method::PUT {
                    assert_eq!(status, 201);
                    match n {
                        0 => data = Bytes::from_static(b"{"),
                        1 => {
                            let mut receipt: meshdrive_protocol::PayloadWriteResponse =
                                serde_json::from_slice(&data).unwrap();
                            receipt.generation_id = meshdrive_core::ChunkGenerationId::new();
                            data = serde_json::to_vec(&receipt).unwrap().into();
                        }
                        _ => {
                            signal.notify_one();
                            std::future::pending::<()>().await;
                        }
                    }
                }
                (status, h, data).into_response()
            }
        },
    );
    let proxy = tokio::spawn(async move {
        axum::serve(proxy_tls.listen(listener), router)
            .await
            .unwrap()
    });
    if stage == FaultStage::Scrub {
        let id = rt
            .services()
            .ingest_upload("scrub", None, None, None, body5(b"scrub"))
            .await
            .unwrap()
            .0
            .file_id;
        let svc = rt.services().clone();
        let repo = rt.repo().clone();
        mode.store(3, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let (_, driver) = rt
            .serve_until("127.0.0.1:0".parse().unwrap(), rx)
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(8), published.notified())
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM scrub_progress WHERE scheduled>0 AND checked=0"
            )
            .fetch_one(repo.pool())
            .await
            .unwrap(),
            1
        );
        tx.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), driver)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(svc.verify_file(id).await.is_err());
        mode.store(0, Ordering::SeqCst);
        let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
        assert_eq!(
            rt.services()
                .cluster_summary()
                .await
                .unwrap()
                .recovery
                .checked,
            0
        );
        assert_eq!(
            rt.services()
                .verify_file(id)
                .await
                .unwrap()
                .replicas
                .verified,
            2
        );
        proxy.abort();
        return;
    }
    if recovery {
        // Publish RF2 while A is excluded. Now drain B, making A the only
        // possible replacement. Interrupt the driver after A fsyncs the PUT.
        let third = node("third").await;
        enroll(&rt, &third, "third").await;
        sqlx::query("UPDATE storage_nodes SET operational_intent='DRAINING' WHERE node_id=?")
            .bind(a.node_id.to_string())
            .execute(pool)
            .await
            .unwrap();
        let id = rt
            .services()
            .ingest_upload("repair", None, None, None, body5(b"repair"))
            .await
            .unwrap()
            .0
            .file_id;
        sqlx::query("UPDATE storage_nodes SET operational_intent=CASE WHEN node_id=? THEN 'DRAINING' ELSE 'ACTIVE' END").bind(b.node_id.to_string()).execute(pool).await.unwrap();
        mode.store(2, Ordering::SeqCst);
        let repo = rt.repo().clone();
        let svc = rt.services().clone();
        let addr = "127.0.0.1:0".parse().unwrap();
        let (stop, rx) = oneshot::channel();
        let (_, driver) = rt.serve_until(addr, rx).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(12), published.notified())
            .await
            .unwrap();
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM capacity_reservations JOIN repair_attempts USING(upload_id) WHERE state='WRITING'").fetch_one(repo.pool()).await.unwrap(),1);
        assert_eq!(svc.verify_file(id).await.unwrap().replicas.verified, 2);
        stop.send(()).unwrap();
        driver.await.unwrap().unwrap();
        assert!(svc.verify_file(id).await.is_err());
        let rt = CoordinatorRuntime::start(cfg, true).await.unwrap();
        let repo = rt.repo().clone();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM capacity_reservations WHERE state='UNCERTAIN'"
            )
            .fetch_one(repo.pool())
            .await
            .unwrap(),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM storage_nodes WHERE operational_intent='DRAINING'"
            )
            .fetch_one(repo.pool())
            .await
            .unwrap(),
            1
        );
        let svc = rt.services().clone();
        let (stop, rx) = oneshot::channel();
        mode.store(4, Ordering::SeqCst);
        let (_, driver) = rt.serve_until(addr, rx).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), published.notified())
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM repair_jobs WHERE state='BLOCKED')",
            )
            .fetch_one(repo.pool())
            .await
            .unwrap()
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM capacity_reservations WHERE state='UNCERTAIN'"
            )
            .fetch_one(repo.pool())
            .await
            .unwrap(),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM durable_replicas")
                .fetch_one(repo.pool())
                .await
                .unwrap(),
            2
        );
        mode.store(0, Ordering::SeqCst);
        tokio::time::timeout(std::time::Duration::from_secs(12), async {
            loop {
                if sqlx::query_scalar::<_, i64>("SELECT count(*) FROM durable_replicas")
                    .fetch_one(repo.pool())
                    .await
                    .unwrap()
                    == 3
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(svc.verify_file(id).await.unwrap().replicas.verified, 3);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM capacity_reservations")
                .fetch_one(repo.pool())
                .await
                .unwrap(),
            3
        );
        stop.send(()).unwrap();
        driver.await.unwrap().unwrap();
        proxy.abort();
        return;
    }
    let svc = rt.services();
    let id = svc
        .ingest_upload("lost", None, None, None, body5(b"first"))
        .await
        .unwrap()
        .0
        .file_id;
    assert_eq!(svc.verify_file(id).await.unwrap().replicas.verified, 2);
    mode.store(1, Ordering::SeqCst);
    assert!(
        svc.ingest_upload("bad", None, None, None, body5(b"second"))
            .await
            .is_err()
    );
    mode.store(2, Ordering::SeqCst);
    let service = svc.clone();
    let upload = tokio::spawn(async move {
        service
            .ingest_upload("cancel", None, None, None, body5(b"third"))
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), published.notified())
        .await
        .unwrap();
    upload.abort();
    assert!(upload.await.is_err());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sqlx::query_scalar::<_, i64>("SELECT count(*) FROM uploads WHERE state='ABORTED'")
            .fetch_one(pool)
            .await
            .unwrap()
            == 0
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM capacity_reservations WHERE state='UNCERTAIN' AND node_id=?"
        )
        .bind(a.node_id.to_string())
        .fetch_one(pool)
        .await
        .unwrap(),
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM files")
            .fetch_one(pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(read5(&rt, id).await.unwrap(), b"first");
    proxy.abort();
}

fn openssl(dir: &TempDir, args: &[&str]) {
    let output = std::process::Command::new("openssl")
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "certificate fixture failed");
}
fn issue(
    dir: &TempDir,
    name: &str,
    san: &str,
    eku: &str,
    days: &str,
) -> meshdrive_protocol::tls::Identity {
    let key = format!("{name}.key");
    let cert = format!("{name}.pem");
    openssl(
        dir,
        &[
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-keyout",
            &key,
            "-out",
            "req.csr",
            "-subj",
            "/CN=fixture",
        ],
    );
    fs::write(dir.path().join("ext"),format!("subjectAltName={san}\nextendedKeyUsage={eku}\nbasicConstraints=critical,CA:FALSE\nauthorityKeyIdentifier=keyid:always\n")).unwrap();
    if days == "-1" {
        // Explicit historical validity dates also work on OpenSSL 3.
        fs::write(dir.path().join("index"), "").unwrap();
        fs::write(dir.path().join("serial"), "10\n").unwrap();
        fs::write(dir.path().join("issuer.conf"),"[ca]\ndefault_ca=local\n[local]\ncertificate=ca.pem\nprivate_key=ca.key\nnew_certs_dir=.\ndatabase=index\nserial=serial\ndefault_md=sha256\npolicy=policy\n[policy]\ncommonName=supplied\n").unwrap();
        openssl(
            dir,
            &[
                "ca",
                "-batch",
                "-notext",
                "-config",
                "issuer.conf",
                "-startdate",
                "200101000000Z",
                "-enddate",
                "200102000000Z",
                "-in",
                "req.csr",
                "-extfile",
                "ext",
                "-out",
                &cert,
            ],
        );
    } else {
        openssl(
            dir,
            &[
                "x509", "-req", "-in", "req.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-days",
                days, "-extfile", "ext", "-out", &cert,
            ],
        );
    }
    meshdrive_protocol::tls::Identity {
        certificate: dir.path().join(cert),
        private_key: dir.path().join(key),
    }
}
fn secure_config(dir: &TempDir) -> CoordinatorConfig {
    openssl(
        dir,
        &[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-keyout",
            "ca.key",
            "-out",
            "ca.pem",
            "-days",
            "3",
            "-subj",
            "/CN=fixture-root",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "subjectKeyIdentifier=hash",
        ],
    );
    let mut cfg = coord_remote_config(dir);
    cfg.development_mode = false;
    cfg.default_replication_factor = None;
    cfg.tls = Some(issue(dir, "coordinator", "IP:127.0.0.1", "serverAuth", "2"));
    cfg.admin_token = None;
    cfg.master_key_file = Some(dir.path().join("master.key"));
    meshdrive_coordinator::crypto::provision(cfg.master_key_file.as_ref().unwrap()).unwrap();
    cfg.node_ca_file = Some(dir.path().join("ca.pem"));
    cfg.remote_request_timeout_secs = 1;
    cfg
}

async fn secure_node(
    dir: &TempDir,
    name: &str,
    identity: meshdrive_protocol::tls::Identity,
) -> TestNode {
    let mut cfg = NodeConfig::development_defaults(
        dir.path().join(format!("{name}-state")),
        dir.path().join(format!("{name}-root")),
    );
    cfg.development_mode = false;
    cfg.node_name = name.to_owned();
    cfg.tls = Some(identity);
    let node_id = meshdrive_core::NodeId::new();
    cfg.expected_node_id = Some(node_id);
    let token_path = dir
        .path()
        .join("coord-state/credentials")
        .join(node_id.to_string());
    let verifier = dir.path().join(format!("{name}.verifier"));
    meshdrive_node::auth::provision_node_credential_files(&token_path, &verifier).unwrap();
    cfg.credential_verifier_file = Some(verifier);
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = NodeRuntime::start(cfg.clone())
        .await
        .unwrap()
        .serve_until("127.0.0.1:0".parse().unwrap(), rx)
        .await
        .unwrap();
    TestNode {
        node_id,
        addr,
        token_path,
        cfg,
        shutdown_tx: Some(tx),
        handle: Some(handle),
    }
}
fn enrollment(n: &TestNode) -> EnrollNodeRequest {
    EnrollNodeRequest {
        expected_node_id: n.node_id,
        display_name: n.cfg.node_name.clone(),
        endpoint_url: format!("https://{}", n.addr),
        outbound_credential_ref: n.token_path.to_string_lossy().into_owned(),
        failure_domain: None,
    }
}
#[tokio::test]
async fn secure_tls_certificate_policy_and_handshake_limits() {
    let dir = TempDir::new().unwrap();
    let cfg = secure_config(&dir);
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    for (name, san, purpose, days) in [
        ("wrong", "DNS:elsewhere.invalid", "serverAuth", "2"),
        ("client", "IP:127.0.0.1", "clientAuth", "2"),
        ("expired", "IP:127.0.0.1", "serverAuth", "-1"),
    ] {
        let n = secure_node(&dir, name, issue(&dir, name, san, purpose, days)).await;
        assert!(
            rt.services().enroll_node(enrollment(&n)).await.is_err(),
            "{name}"
        );
    }
    let foreign = TempDir::new().unwrap();
    let _ = secure_config(&foreign);
    let foreign_node = secure_node(
        &dir,
        "foreign",
        issue(&foreign, "foreign", "IP:127.0.0.1", "serverAuth", "2"),
    )
    .await;
    assert!(
        rt.services()
            .enroll_node(enrollment(&foreign_node))
            .await
            .is_err()
    );
    let n = secure_node(
        &dir,
        "valid",
        issue(&dir, "valid", "IP:127.0.0.1", "serverAuth", "2"),
    )
    .await;
    let mut req = enrollment(&n);
    req.endpoint_url = format!("http://{}", n.addr);
    assert!(matches!(
        rt.services().enroll_node(req).await,
        Err(CoordinatorError::InvalidInput(_))
    ));
    let slow = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stalled = enrollment(&n);
    stalled.endpoint_url = format!("https://{}", slow.local_addr().unwrap());
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_secs(4),
            rt.services().enroll_node(stalled)
        )
        .await
        .unwrap()
        .is_err()
    );
    let mut redirect = enrollment(&n);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    redirect.endpoint_url = format!("https://{}", listener.local_addr().unwrap());
    let location = format!("https://{}/internal/v1/identity", n.addr);
    let trap = axum::Router::new()
        .fallback(move || async move { axum::response::Redirect::temporary(&location) });
    let tls = meshdrive_protocol::tls::Server::load(cfg.tls.as_ref()).unwrap();
    let task = tokio::spawn(async move { axum::serve(tls.listen(listener), trap).await.unwrap() });
    assert!(rt.services().enroll_node(redirect).await.is_err());
    task.abort();
    let saved = fs::read(&n.token_path).unwrap();
    fs::write(
        &n.token_path,
        b"0000000000000000000000000000000000000000000000000000000000000000",
    )
    .unwrap();
    assert!(rt.services().enroll_node(enrollment(&n)).await.is_err());
    fs::write(&n.token_path, saved).unwrap();
    let mut switched = enrollment(&n);
    switched.expected_node_id = meshdrive_core::NodeId::new();
    let token = dir
        .path()
        .join("coord-state/credentials")
        .join(switched.expected_node_id.to_string());
    fs::copy(&n.token_path, &token).unwrap();
    switched.outbound_credential_ref = token.to_string_lossy().into_owned();
    assert!(rt.services().enroll_node(switched).await.is_err());
    assert_eq!(
        rt.services().cluster_summary().await.unwrap().total_nodes,
        0
    );
    rt.services().enroll_node(enrollment(&n)).await.unwrap();
}

#[tokio::test]
async fn encrypted_outer_digest_cannot_replace_aead_or_enable_plaintext() {
    let dir = TempDir::new().unwrap();
    let cfg = secure_config(&dir);
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let svc = rt.services();
    let mut roots = vec![];
    let mut nodes = vec![];
    for name in ["a", "b"] {
        let n = secure_node(
            &dir,
            name,
            issue(&dir, name, "IP:127.0.0.1", "serverAuth", "2"),
        )
        .await;
        svc.enroll_node(enrollment(&n)).await.unwrap();
        roots.push(n.cfg.storage_root.clone());
        nodes.push(n);
    }
    let pool = rt.repo().pool();
    sqlx::query("UPDATE node_health SET allocatable_bytes=56")
        .execute(pool)
        .await
        .unwrap();
    assert!(
        svc.ingest_upload("too-big", None, None, None, body5(b"12345"))
            .await
            .is_err()
    );
    svc.poll_nodes_once().await.unwrap();
    let id = svc
        .ingest_upload("file", None, None, None, body5(b"first"))
        .await
        .unwrap()
        .0
        .file_id;
    let other = svc
        .ingest_upload("other", None, None, None, body5(b"other"))
        .await
        .unwrap()
        .0
        .file_id;
    let generation = rt.repo().get_committed_file_chunks(id).await.unwrap().1[0].generation_id;
    let second = rt.repo().get_committed_file_chunks(other).await.unwrap().1[0].generation_id;
    let path = |root: &PathBuf, g: meshdrive_core::ChunkGenerationId| {
        root.join("chunks")
            .join(&g.to_string()[..2])
            .join(format!("{g}.mchk"))
    };
    let raw = fs::read(path(&roots[0], generation)).unwrap();
    assert_eq!(raw.len(), 57);
    assert_eq!(read5(&rt, id).await.unwrap(), b"first");
    assert!(
        sqlx::query("UPDATE chunk_replicas SET expected_payload_digest='invalid'")
            .execute(pool)
            .await
            .is_err()
    );
    // Isolated fixture only. Simulate a forged trusted descriptor, so the
    // physical digest check succeeds and the cryptographic boundary is tested.
    sqlx::query("DROP TRIGGER immutable_descriptor")
        .execute(pool)
        .await
        .unwrap();
    let mut cases = Vec::new();
    for i in [0, 4, 6, 8, 32, 36, 56] {
        let mut tampered = raw.clone();
        tampered[i] ^= 1;
        cases.push(tampered);
    }
    cases.push(fs::read(path(&roots[0], second)).unwrap());
    let mut legacy = meshdrive_storage::encode_dev_payload(b"first");
    legacy.resize(57, 0);
    cases.push(legacy);
    for bytes in cases {
        for root in &roots {
            fs::write(path(root, generation), &bytes).unwrap();
        }
        let digest = meshdrive_core::hash_payload(&bytes).to_string();
        for statement in [
            "UPDATE chunk_generations SET payload_digest=? WHERE generation_id=?",
            "UPDATE chunk_replicas SET expected_payload_digest=? WHERE generation_id=?",
        ] {
            sqlx::query(statement)
                .bind(&digest)
                .bind(generation.to_string())
                .execute(pool)
                .await
                .unwrap();
        }
        assert!(read5(&rt, id).await.is_err());
        assert_eq!(
            svc.verify_file(id)
                .await
                .unwrap()
                .replicas
                .authentication_failed,
            2
        );
        assert_eq!(svc.cluster_summary().await.unwrap().replication.corrupt, 2);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM chunk_replicas WHERE generation_id=? AND observation='AEAD_FAILED'").bind(generation.to_string()).fetch_one(pool).await.unwrap(),2);
        assert!(
            svc.ingest_upload("reuse", None, None, None, body5(b"first"))
                .await
                .is_err()
        );
    }
    assert_eq!(read5(&rt, other).await.unwrap(), b"other");
    drop(rt);
    let legacy = coord_remote_config(&dir);
    assert!(CoordinatorRuntime::start(legacy, true).await.is_err());
}

#[tokio::test]
async fn secure_start_rejects_short_admin_credentials() {
    let dir = TempDir::new().unwrap();
    let cfg = secure_config(&dir);
    fs::create_dir_all(&cfg.state_dir).unwrap();
    let path = cfg.state_dir.join("admin.token");
    fs::write(&path, b"0123456789abcdef0123456789abcdef").unwrap();
    fs::set_permissions(
        &path,
        <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )
    .unwrap();
    assert!(CoordinatorRuntime::start(cfg, true).await.is_err());
}

#[tokio::test]
async fn plaintext_cluster_refuses_secure_reinterpretation_and_remains_readable() {
    let dir = TempDir::new().unwrap();
    let secure = secure_config(&dir);
    let legacy = coord_remote_config(&dir);
    let rt = CoordinatorRuntime::start(legacy.clone(), true)
        .await
        .unwrap();
    let n = spawn_node(&dir, "legacy", "legacy-test").await;
    enroll(&rt, &n, "legacy").await;
    let id = rt
        .services()
        .ingest_with_rf(Some(1), "old", None, None, None, body5(b"legacy"))
        .await
        .unwrap()
        .0
        .file_id;
    drop(rt);
    assert!(CoordinatorRuntime::start(secure, true).await.is_err());
    let restored = CoordinatorRuntime::start(legacy, true).await.unwrap();
    assert_eq!(read5(&restored, id).await.unwrap(), b"legacy");
}

#[tokio::test]
async fn recovery_scrub_rejects_all_bad_sources_then_restores_shared_rf() {
    use std::time::Duration;
    let dir = TempDir::new().unwrap();
    let mut cfg = secure_config(&dir);
    cfg.recovery.interval = 1;
    cfg.recovery.scrub_interval = 1;
    cfg.recovery.retry = 1;
    let rt = CoordinatorRuntime::start(cfg.clone(), true).await.unwrap();
    let mut nodes = Vec::new();
    for name in ["left", "right", "spare"] {
        let n = secure_node(
            &dir,
            name,
            issue(&dir, name, "IP:127.0.0.1", "serverAuth", "2"),
        )
        .await;
        enroll(&rt, &n, name).await;
        nodes.push(n);
    }
    let svc = rt.services().clone();
    let high = svc
        .ingest_upload("high", None, None, None, body5(b"shared"))
        .await
        .unwrap()
        .0
        .file_id;
    let low = svc
        .ingest_with_rf(Some(1), "low", None, None, None, body5(b"shared"))
        .await
        .unwrap()
        .0
        .file_id;
    let repo = rt.repo().clone();
    let generation = repo.get_committed_file_chunks(high).await.unwrap().1[0]
        .generation_id
        .to_string();
    let paths: Vec<_> = nodes
        .iter()
        .map(|n| {
            n.cfg
                .storage_root
                .join("chunks")
                .join(&generation[..2])
                .join(format!("{generation}.mchk"))
        })
        .collect();
    let mut existing = paths.iter().filter(|p| p.exists());
    let a = existing.next().unwrap();
    let b = existing.next().unwrap();
    let dest = paths.iter().find(|p| !p.exists()).unwrap();
    let original = fs::read(a).unwrap();
    let mut bad = original.clone();
    bad[36] ^= 1;
    fs::write(a, &bad).unwrap();
    fs::write(b, &bad).unwrap();
    let (stop, rx) = oneshot::channel();
    let (_, driver) = rt
        .serve_until("127.0.0.1:0".parse().unwrap(), rx)
        .await
        .unwrap();
    let wait = async |sql: &'static str| {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                if sqlx::query_scalar::<_, bool>(sql)
                    .fetch_one(repo.pool())
                    .await
                    .unwrap()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
    };
    wait(
        "SELECT EXISTS(SELECT 1 FROM repair_jobs WHERE state='BLOCKED' AND last_error='INTEGRITY')",
    )
    .await;
    assert!(!dest.exists());
    assert_eq!(svc.verify_file(high).await.unwrap().replicas.corrupt, 2);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT rf FROM protection")
            .fetch_one(repo.pool())
            .await
            .unwrap(),
        2
    );
    // Fixture-only restoration, simulating offline operator recovery.
    fs::write(a, &original).unwrap();
    wait("SELECT EXISTS(SELECT 1 FROM repair_jobs WHERE state='COMPLETED')").await;
    assert_eq!(fs::read(dest).unwrap(), original);
    assert_eq!(fs::read(b).unwrap(), bad);
    assert_eq!(svc.verify_file(low).await.unwrap().replicas.verified, 2);
    svc.delete_file(high).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT rf FROM protection")
            .fetch_one(repo.pool())
            .await
            .unwrap(),
        1
    );
    let prior = svc.cluster_summary().await.unwrap().recovery.checked;
    assert!(prior > 0);
    stop.send(()).unwrap();
    driver.await.unwrap().unwrap();
    let restored = CoordinatorRuntime::start(cfg, true).await.unwrap();
    assert!(
        restored
            .services()
            .cluster_summary()
            .await
            .unwrap()
            .recovery
            .checked
            >= prior
    );
    assert_eq!(read5(&restored, low).await.unwrap(), b"shared");
}

#[test]
fn recovery_policy_rejects_unbounded_or_invalid_work() {
    let dir = TempDir::new().unwrap();
    let cfg = secure_config(&dir);
    for key in [
        "workers=0",
        "scrub_workers=5",
        "outage_grace=999999",
        "interval=0",
        "retry=10\nretry_max=2",
    ] {
        let mut bad = cfg.clone();
        bad.recovery = toml::from_str(key).unwrap();
        assert!(bad.validate(true).is_err());
    }
}
