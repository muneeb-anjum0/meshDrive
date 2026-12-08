//! End-to-end Phase 3 HTTP coordinator demonstration.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;

use meshdrive_coordinator::{CoordinatorConfig, CoordinatorRuntime};
use meshdrive_core::SecretString;
use meshdrive_protocol::{FileInspectResponse, FileListResponse, FileMetadata};
use tempfile::TempDir;
use tokio::sync::oneshot;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new()?;
    let mut cfg = CoordinatorConfig::development_defaults(
        dir.path().join("state"),
        dir.path().join("payloads"),
    );
    cfg.chunk_size_bytes = 1024;
    cfg.admin_token = Some(SecretString::new("demo-admin-token"));

    let rt = CoordinatorRuntime::start(cfg.clone(), true).await?;
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await?;
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();
    let auth = "Bearer demo-admin-token";

    assert_eq!(
        client.get(format!("{base}/health")).send().await?.status(),
        200
    );
    assert_eq!(
        client.get(format!("{base}/ready")).send().await?.status(),
        200
    );

    let sample = b"MeshDrive Phase 3 coordinator end-to-end verification payload!".repeat(30);
    let up1: FileMetadata = client
        .post(format!("{base}/api/v1/files"))
        .header("authorization", auth)
        .header("x-file-name", "report.txt")
        .body(sample.clone())
        .send()
        .await?
        .json()
        .await?;

    let list: FileListResponse = client
        .get(format!("{base}/api/v1/files"))
        .header("authorization", auth)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(list.total, 1);

    let insp: FileInspectResponse = client
        .get(format!("{base}/api/v1/files/{}", up1.file_id))
        .header("authorization", auth)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(insp.file.name, "report.txt");

    let dl = client
        .get(format!("{base}/api/v1/files/{}/download", up1.file_id))
        .header("authorization", auth)
        .send()
        .await?
        .bytes()
        .await?;
    assert_eq!(dl.as_ref(), sample.as_slice());

    // Restart coordinator and verify persistence + deduplication across restart
    let _ = tx.send(());
    handle.await??;

    let rt2 = CoordinatorRuntime::start(cfg, true).await?;
    let (tx2, rx2) = oneshot::channel();
    let (addr2, handle2) = rt2
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx2)
        .await?;
    let base2 = format!("http://{addr2}");

    let up2: FileMetadata = client
        .post(format!("{base2}/api/v1/files"))
        .header("authorization", auth)
        .header("x-file-name", "report-copy.txt")
        .body(sample.clone())
        .send()
        .await?
        .json()
        .await?;

    let renamed: FileMetadata = client
        .patch(format!("{base2}/api/v1/files/{}", up1.file_id))
        .header("authorization", auth)
        .json(&serde_json::json!({ "name": "report-renamed.txt" }))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(renamed.name, "report-renamed.txt");

    client
        .delete(format!("{base2}/api/v1/files/{}", up1.file_id))
        .header("authorization", auth)
        .send()
        .await?;

    let dl2 = client
        .get(format!("{base2}/api/v1/files/{}/download", up2.file_id))
        .header("authorization", auth)
        .send()
        .await?
        .bytes()
        .await?;
    assert_eq!(dl2.as_ref(), sample.as_slice());

    println!("MeshDrive Phase 3 coordinator demonstration");
    println!("Uploaded & restarted: verified");
    println!("Files: {}, {}", up1.file_id, up2.file_id);
    println!("Shared content after logical delete: verified");

    let _ = tx2.send(());
    handle2.await??;
    Ok(())
}
