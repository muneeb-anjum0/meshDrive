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
    for (query, header) in [("?replication_factor=2", "1"), ("", "2")] {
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
    assert!(
        rt.services()
            .ingest_upload("unavailable", None, None, None, body())
            .await
            .is_err()
    );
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
