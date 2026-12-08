//! Router-level tests for auth, upload, download, idempotency, rename, delete, and verify.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use meshdrive_coordinator::{CoordinatorConfig, CoordinatorRuntime};
use meshdrive_core::{FileId, SecretString, hash_plaintext_chunk};
use meshdrive_protocol::{
    ErrorResponse, FileInspectResponse, FileListResponse, FileMetadata, TransferListResponse,
    VerificationStatus, VerifyFileResponse,
};
use tempfile::TempDir;
use tower::ServiceExt;

fn test_config(dir: &TempDir) -> CoordinatorConfig {
    let mut cfg = CoordinatorConfig::development_defaults(
        dir.path().join("state"),
        dir.path().join("payloads"),
    );
    cfg.chunk_size_bytes = 64;
    cfg.max_upload_bytes = 4096;
    cfg.admin_token = Some(SecretString::new("test-admin-token-0123456789"));
    cfg
}

#[tokio::test]
async fn auth_and_health_boundaries() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let app = rt.router();

    // Public liveness & readiness
    let h = app
        .clone()
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(h.status(), StatusCode::OK);

    let r = app
        .clone()
        .oneshot(Request::get("/ready").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // Missing / invalid auth on protected endpoint
    for auth in [
        None,
        Some("Basic abc"),
        Some("Bearer wrong-token"),
        Some("Bearer "),
    ] {
        let mut builder = Request::get("/api/v1/files");
        if let Some(a) = auth {
            builder = builder.header(header::AUTHORIZATION, a);
        }
        let res = app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let err: ErrorResponse = serde_json::from_slice(&bytes).unwrap();
        assert!(!err.error.message.contains("test-admin-token"));
    }
}

#[tokio::test]
async fn upload_download_dedup_idempotency_rename_delete_and_verify() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let app = rt.router();
    let auth = "Bearer test-admin-token-0123456789";

    // 1. Empty file upload + download
    let empty_res = app
        .clone()
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, auth)
                .header("x-file-name", "empty.bin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_res.status(), StatusCode::CREATED);
    let empty_meta: FileMetadata =
        serde_json::from_slice(&empty_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(empty_meta.size_bytes.as_u64(), 0);
    assert_eq!(empty_meta.chunk_count, 0);

    // 2. Multi-chunk binary upload with repeated chunk + Idempotency-Key
    let mut payload = vec![0x11_u8; 64];
    payload.extend_from_slice(&[0x22_u8; 64]);
    payload.extend_from_slice(&[0x11_u8; 64]);
    payload.extend_from_slice(b"tail");
    let expected_digest = hash_plaintext_chunk(&payload);

    let up_res = app
        .clone()
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, auth)
                .header("x-file-name", "data.bin")
                .header("idempotency-key", "key-1")
                .header("x-expected-size", payload.len().to_string())
                .header("x-expected-digest", expected_digest.to_string())
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up_res.status(), StatusCode::CREATED);
    let file_meta: FileMetadata =
        serde_json::from_slice(&up_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(file_meta.chunk_count, 4);
    assert_eq!(file_meta.file_plaintext_digest, expected_digest);

    // 3. Idempotent retry returns 200 OK with same FileId
    let retry_res = app
        .clone()
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, auth)
                .header("x-file-name", "data.bin")
                .header("idempotency-key", "key-1")
                .header("x-expected-size", payload.len().to_string())
                .header("x-expected-digest", expected_digest.to_string())
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(retry_res.status(), StatusCode::OK);
    let retry_meta: FileMetadata =
        serde_json::from_slice(&retry_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(retry_meta.file_id, file_meta.file_id);

    // 4. Conflicting Idempotency-Key returns 409 IDEMPOTENCY_CONFLICT
    let conflict_key = app
        .clone()
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, auth)
                .header("x-file-name", "other.bin")
                .header("idempotency-key", "key-1")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_key.status(), StatusCode::CONFLICT);

    // 5. List, Inspect, Download, Verify
    let list_res = app
        .clone()
        .oneshot(
            Request::get("/api/v1/files?search=data")
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let list: FileListResponse =
        serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(list.total, 1);

    let insp_res = app
        .clone()
        .oneshot(
            Request::get(format!("/api/v1/files/{}", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let insp: FileInspectResponse =
        serde_json::from_slice(&insp_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(insp.manifest_entries.len(), 4);

    let dl_res = app
        .clone()
        .oneshot(
            Request::get(format!("/api/v1/files/{}/download", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_res.status(), StatusCode::OK);
    let dl_bytes = dl_res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(dl_bytes.as_ref(), payload.as_slice());

    let ver_res = app
        .clone()
        .oneshot(
            Request::post(format!("/api/v1/files/{}/verify", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let ver: VerifyFileResponse =
        serde_json::from_slice(&ver_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(ver.status, VerificationStatus::Valid);

    // 6. Upload second file with same content -> reuses canonical chunks
    let up2 = app
        .clone()
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, auth)
                .header("x-file-name", "copy.bin")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up2.status(), StatusCode::CREATED);
    let copy_meta: FileMetadata =
        serde_json::from_slice(&up2.into_body().collect().await.unwrap().to_bytes()).unwrap();

    // 7. Rename & Logical delete (idempotent) + shared chunks remain downloadable via copy.bin
    let ren = app
        .clone()
        .oneshot(
            Request::patch(format!("/api/v1/files/{}", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"renamed.bin"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ren.status(), StatusCode::OK);

    let del1 = app
        .clone()
        .oneshot(
            Request::delete(format!("/api/v1/files/{}", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del1.status(), StatusCode::OK);
    let del2 = app
        .clone()
        .oneshot(
            Request::delete(format!("/api/v1/files/{}", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del2.status(), StatusCode::OK);

    // Deleted file cannot be downloaded, but copy.bin still downloads cleanly
    let dl_deleted = app
        .clone()
        .oneshot(
            Request::get(format!("/api/v1/files/{}/download", file_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_deleted.status(), StatusCode::NOT_FOUND);

    let dl_copy = app
        .clone()
        .oneshot(
            Request::get(format!("/api/v1/files/{}/download", copy_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_copy.status(), StatusCode::OK);
    assert_eq!(
        dl_copy
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .as_ref(),
        payload.as_slice()
    );

    // 8. Transfers endpoint lists uploads
    let tr_res = app
        .clone()
        .oneshot(
            Request::get("/api/v1/transfers")
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let tr: TransferListResponse =
        serde_json::from_slice(&tr_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(tr.total >= 3);

    // 9. Corrupt chunk on disk -> verify reports CORRUPTED
    let tail_gen = insp.manifest_entries[3].generation_id;
    let hex = tail_gen.to_string();
    let chunk_path = dir
        .path()
        .join("payloads")
        .join("payloads")
        .join(&hex[..2])
        .join(format!("{hex}.devchunk"));
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&chunk_path)
            .unwrap();
        f.seek(SeekFrom::End(-1)).unwrap();
        f.write_all(&[0xff]).unwrap();
    }
    let ver_corrupt = app
        .clone()
        .oneshot(
            Request::post(format!("/api/v1/files/{}/verify", copy_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let vc: VerifyFileResponse =
        serde_json::from_slice(&ver_corrupt.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(vc.status, VerificationStatus::Corrupted);

    // Delete chunk -> verify reports MISSING
    fs::remove_file(&chunk_path).unwrap();
    let ver_missing = app
        .clone()
        .oneshot(
            Request::post(format!("/api/v1/files/{}/verify", copy_meta.file_id))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let vm: VerifyFileResponse =
        serde_json::from_slice(&ver_missing.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(vm.status, VerificationStatus::Missing);
}

#[tokio::test]
async fn rejects_oversized_invalid_filenames_and_missing_files() {
    let dir = TempDir::new().unwrap();
    let rt = CoordinatorRuntime::start(test_config(&dir), true)
        .await
        .unwrap();
    let app = rt.router();
    let auth = "Bearer test-admin-token-0123456789";

    for bad_name in ["", ".", "..", "../etc/passwd", "a/b.txt", "a\\b.txt"] {
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/v1/files")
                    .header(header::AUTHORIZATION, auth)
                    .header("x-file-name", bad_name)
                    .body(Body::from("hi"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "name={bad_name:?}");
    }

    // Exceeds max_upload_bytes (4096) without Content-Length hint
    let big = vec![0x55_u8; 5000];
    let res = app
        .clone()
        .oneshot(
            Request::post("/api/v1/files")
                .header(header::AUTHORIZATION, auth)
                .header("x-file-name", "too-big.bin")
                .body(Body::from(big))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let missing_id = FileId::new();
    let not_found = app
        .oneshot(
            Request::get(format!("/api/v1/files/{missing_id}"))
                .header(header::AUTHORIZATION, auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(not_found.status(), StatusCode::NOT_FOUND);
}
