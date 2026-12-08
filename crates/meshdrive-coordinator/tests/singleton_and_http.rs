//! Singleton lock and real TCP HTTP listener streaming tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::process::Command;

use meshdrive_coordinator::{CoordinatorConfig, CoordinatorError, CoordinatorRuntime};
use meshdrive_core::SecretString;
use meshdrive_protocol::{FileInspectResponse, FileMetadata};
use tempfile::TempDir;
use tokio::sync::oneshot;

fn test_config(dir: &TempDir) -> CoordinatorConfig {
    let mut cfg = CoordinatorConfig::development_defaults(
        dir.path().join("state"),
        dir.path().join("payloads"),
    );
    cfg.chunk_size_bytes = 64;
    cfg.max_upload_bytes = 1024 * 1024;
    cfg.admin_token = Some(SecretString::new("http-test-token"));
    cfg
}

#[tokio::test]
async fn singleton_lock_rejects_second_instance_until_first_exits() {
    let dir = TempDir::new().unwrap();
    let rt1 = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();

    // Second coordinator against same state_dir must fail with Conflict
    let err = match CoordinatorRuntime::start(test_config(&dir), true).await {
        Ok(_) => panic!("second coordinator should have been rejected by singleton lock"),
        Err(e) => e,
    };
    assert!(matches!(err, CoordinatorError::Conflict(_)));

    drop(rt1);

    // After exit, a new coordinator can acquire the lock
    let _rt2 = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
}

#[tokio::test]
async fn subprocess_second_coordinator_exits_nonzero_while_lock_held() {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("state");
    let payload_dir = dir.path().join("payloads");
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();

    let cfg_path = dir.path().join("coord.toml");
    let toml_cfg = format!(
        "state_dir = {:?}\npayload_dir = {:?}\ndevelopment_mode = true\nbind_addr = \"127.0.0.1:0\"\n",
        state_dir, payload_dir
    );
    fs::write(&cfg_path, toml_cfg).unwrap();

    let bin = env!("CARGO_BIN_EXE_meshdrive-coordinator");
    let status = Command::new(bin).arg(&cfg_path).status().unwrap();
    assert!(!status.success());

    drop(rt);
}

#[tokio::test]
async fn real_tcp_http_upload_download_and_midstream_corruption_abort() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let (tx, rx) = oneshot::channel();
    let (addr, handle) = rt
        .serve_until(SocketAddr::from(([127, 0, 0, 1], 0)), rx)
        .await
        .unwrap();

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let auth = "Bearer http-test-token";

    let mut payload = vec![0x44_u8; 64];
    payload.extend_from_slice(&[0x55_u8; 64]);

    let up = client
        .post(format!("{base}/api/v1/files"))
        .header("authorization", auth)
        .header("x-file-name", "http.bin")
        .body(payload.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(up.status(), 201);
    let meta: FileMetadata = up.json().await.unwrap();

    // Download over real TCP socket
    let dl = client
        .get(format!("{base}/api/v1/files/{}/download", meta.file_id))
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    assert_eq!(dl.status(), 200);
    let body = dl.bytes().await.unwrap();
    assert_eq!(body.as_ref(), payload.as_slice());

    // Corrupt second chunk on disk so chunk 0 streams (200 OK already sent) and chunk 1 aborts mid-stream
    let insp: FileInspectResponse = client
        .get(format!("{base}/api/v1/files/{}", meta.file_id))
        .header("authorization", auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let gen2 = insp.manifest_entries[1].generation_id.to_string();
    let path2 = dir
        .path()
        .join("payloads")
        .join("payloads")
        .join(&gen2[..2])
        .join(format!("{gen2}.devchunk"));
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path2)
            .unwrap();
        f.seek(SeekFrom::End(-1)).unwrap();
        f.write_all(&[0x99]).unwrap();
    }

    let broken_dl = client
        .get(format!("{base}/api/v1/files/{}/download", meta.file_id))
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    assert_eq!(broken_dl.status(), 200);
    // Reading full body must fail because stream aborted before Content-Length
    assert!(broken_dl.bytes().await.is_err());

    let _ = tx.send(());
    handle.await.unwrap().unwrap();
}
