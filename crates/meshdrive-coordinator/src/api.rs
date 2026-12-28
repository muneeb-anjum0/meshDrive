//! Coordinator HTTP router, middleware, and versioned `/api/v1/` handlers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use meshdrive_core::{ByteCount, FileId, NodeId, PlaintextDigest, UploadId};
use meshdrive_protocol::{
    CURRENT_PROTOCOL_VERSION, EnrollNodeRequest, HealthResponse, ReadinessResponse,
    RenameFileRequest,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::AdminCredential;
use crate::error::CoordinatorError;
use crate::metadata::DEV_PAYLOAD_FORMAT;
use crate::services::CoordinatorServices;

/// Shared Axum application state.
#[derive(Clone)]
pub struct AppState {
    /// Coordinator application services.
    pub services: CoordinatorServices,
    /// Administrative bearer credential verifier.
    pub auth: AdminCredential,
    /// Readiness flag set after startup reconciliation completes.
    pub ready: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
struct RequestId(String);

/// Builds the complete Axum router with request-ID tracing and authentication boundaries.
pub fn build_router(state: AppState) -> Router {
    let protected_v1 = Router::new()
        .route("/files", get(list_files).post(upload_file))
        .route(
            "/files/{id}",
            get(inspect_file).patch(rename_file).delete(delete_file),
        )
        .route("/files/{id}/download", get(download_file))
        .route("/files/{id}/verify", post(verify_file))
        .route("/transfers", get(list_transfers))
        .route("/transfers/{id}", get(get_transfer))
        .route("/nodes", get(list_nodes).post(enroll_node))
        .route("/nodes/{id}", get(get_node))
        .route("/cluster", get(cluster_summary))
        .merge(crate::recovery_api::routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_auth_and_ready,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .nest("/api/v1", protected_v1)
        .layer(middleware::from_fn(inject_request_id))
        .with_state(state)
}

async fn inject_request_id(mut req: Request, next: Next) -> Response {
    let req_id = Uuid::new_v4().hyphenated().to_string();
    req.extensions_mut().insert(RequestId(req_id.clone()));
    let mut res = next.run(req).await;
    if let Ok(val) = HeaderValue::from_str(&req_id) {
        res.headers_mut().insert("x-request-id", val);
    }
    res
}

async fn require_auth_and_ready(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let req_id = req
        .extensions()
        .get::<RequestId>()
        .map_or_else(|| "unknown".to_owned(), |r| r.0.clone());

    if !state.ready.load(Ordering::Acquire) {
        return CoordinatorError::ServiceUnavailable("coordinator is not ready".to_owned())
            .into_response_with_id(&req_id);
    }

    let auth_header = req.headers().get_all(header::AUTHORIZATION);
    let mut headers = auth_header.iter();
    let auth_header = headers
        .next()
        .filter(|_| headers.next().is_none())
        .and_then(|v| v.to_str().ok());
    if let Err(err) = state.auth.verify_authorization_header(auth_header) {
        return err.into_response_with_id(&req_id);
    }

    next.run(req).await
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_owned(),
        protocol_version: CURRENT_PROTOCOL_VERSION.as_u16(),
    })
}

async fn ready(State(state): State<AppState>) -> Response {
    let is_ready = state.ready.load(Ordering::Acquire);
    let body = ReadinessResponse {
        ready: is_ready,
        development_mode: state.services.cipher.is_none(),
        payload_format: if state.services.cipher.is_some() {
            "mdch_xchacha20poly1305_v1"
        } else {
            DEV_PAYLOAD_FORMAT
        }
        .to_owned(),
        effective_replication_factor: state.services.default_rf(),
    };
    let status = if is_ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body)).into_response()
}

#[derive(Debug, Deserialize)]
struct ListFilesQuery {
    limit: Option<u32>,
    offset: Option<u32>,
    search: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ListTransfersQuery {
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadOptions {
    replication_factor: Option<u8>,
}

async fn upload_file(
    State(state): State<AppState>,
    Query(options): Query<UploadOptions>,
    headers: HeaderMap,
    req: Request,
) -> Response {
    let req_id = req
        .extensions()
        .get::<RequestId>()
        .map_or_else(|| "unknown".to_owned(), |r| r.0.clone());

    let mut requested = options.replication_factor.map(u16::from);
    for name in ["x-replication-factor", "x-meshdrive-replication-factor"] {
        for value in headers.get_all(name) {
            let Some(n) = value.to_str().ok().and_then(|s| s.parse::<u16>().ok()) else {
                return CoordinatorError::InvalidInput("invalid replication factor".into())
                    .into_response_with_id(&req_id);
            };
            if requested.replace(n).is_some_and(|r| r != n) {
                return CoordinatorError::InvalidInput("conflicting replication factors".into())
                    .into_response_with_id(&req_id);
            }
        }
    }
    let Some(raw_name) = upload_name(&headers) else {
        return CoordinatorError::InvalidInput(
            "expected one valid X-File-Name or X-File-Name-Hex".into(),
        )
        .into_response_with_id(&req_id);
    };

    let idempotency_key = match headers.get("idempotency-key") {
        Some(v) => match v.to_str() {
            Ok(s) if !s.trim().is_empty() && s.len() <= 128 => Some(s.trim().to_owned()),
            _ => {
                return CoordinatorError::InvalidInput("invalid Idempotency-Key header".to_owned())
                    .into_response_with_id(&req_id);
            }
        },
        None => None,
    };

    let expected_size = match headers.get("x-expected-size") {
        Some(v) => match v.to_str().ok().and_then(|s| s.parse::<u64>().ok()) {
            Some(n) => Some(ByteCount::new(n)),
            None => {
                return CoordinatorError::InvalidInput("invalid X-Expected-Size header".to_owned())
                    .into_response_with_id(&req_id);
            }
        },
        None => None,
    };

    let expected_digest = match headers.get("x-expected-digest") {
        Some(v) => match v
            .to_str()
            .ok()
            .and_then(|s| s.parse::<PlaintextDigest>().ok())
        {
            Some(d) => Some(d),
            None => {
                return CoordinatorError::InvalidInput(
                    "invalid X-Expected-Digest header (expected 64-char lowercase hex BLAKE3)"
                        .to_owned(),
                )
                .into_response_with_id(&req_id);
            }
        },
        None => None,
    };

    let body_stream = req.into_body().into_data_stream();
    match state
        .services
        .ingest_with_rf(
            requested,
            &raw_name,
            idempotency_key.as_deref(),
            expected_size,
            expected_digest,
            body_stream,
        )
        .await
    {
        Ok((meta, created)) => {
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            (status, Json(meta)).into_response()
        }
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn list_files(
    State(state): State<AppState>,
    Query(q): Query<ListFilesQuery>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    match state
        .services
        .list_files(q.limit, q.offset, q.search.as_deref())
        .await
    {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn inspect_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let file_id = match id.parse::<FileId>() {
        Ok(f) => f,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    match state.services.inspect_file(file_id).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn rename_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let file_id = match id.parse::<FileId>() {
        Ok(f) => f,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    let bytes = match axum::body::to_bytes(req.into_body(), 8 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return CoordinatorError::InvalidInput("invalid or oversized JSON body".to_owned())
                .into_response_with_id(&req_id);
        }
    };
    let payload: RenameFileRequest = match serde_json::from_slice(&bytes) {
        Ok(p) => p,
        Err(_) => {
            return CoordinatorError::InvalidInput("malformed rename JSON body".to_owned())
                .into_response_with_id(&req_id);
        }
    };
    match state.services.rename_file(file_id, &payload.name).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn delete_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let file_id = match id.parse::<FileId>() {
        Ok(f) => f,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    match state.services.delete_file(file_id).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn download_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let file_id = match id.parse::<FileId>() {
        Ok(f) => f,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    match state.services.stream_download(file_id).await {
        Ok((meta, stream)) => {
            let mut resp = Response::new(Body::from_stream(stream));
            *resp.status_mut() = StatusCode::OK;
            let headers = resp.headers_mut();
            if let Ok(len) = HeaderValue::from_str(&meta.size_bytes.as_u64().to_string()) {
                headers.insert(header::CONTENT_LENGTH, len);
            }
            if let Ok(dig) = HeaderValue::from_str(&meta.file_plaintext_digest.to_string()) {
                headers.insert("x-meshdrive-file-digest", dig);
            }
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            resp
        }
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn verify_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let file_id = match id.parse::<FileId>() {
        Ok(f) => f,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    match state.services.verify_file(file_id).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn list_transfers(
    State(state): State<AppState>,
    Query(q): Query<ListTransfersQuery>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    match state.services.list_uploads(q.limit, q.offset).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn get_transfer(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let upload_id = match id.parse::<UploadId>() {
        Ok(u) => u,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    match state.services.get_upload(upload_id).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn list_nodes(
    State(state): State<AppState>,
    Query(q): Query<ListTransfersQuery>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    match state.services.list_nodes(q.limit, q.offset).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn enroll_node(State(state): State<AppState>, req: Request) -> Response {
    let req_id = req_id_from(&req);
    let bytes = match axum::body::to_bytes(req.into_body(), 16 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return CoordinatorError::InvalidInput("invalid or oversized JSON body".to_owned())
                .into_response_with_id(&req_id);
        }
    };
    let payload: EnrollNodeRequest = match serde_json::from_slice(&bytes) {
        Ok(p) => p,
        Err(_) => {
            return CoordinatorError::InvalidInput("malformed node enrollment JSON".to_owned())
                .into_response_with_id(&req_id);
        }
    };
    match state.services.enroll_node(payload).await {
        Ok(res) => (StatusCode::CREATED, Json(res)).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn get_node(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    let req_id = req_id_from(&req);
    let node_id = match id.parse::<NodeId>() {
        Ok(n) => n,
        Err(e) => return CoordinatorError::from(e).into_response_with_id(&req_id),
    };
    match state.services.get_node(node_id).await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn cluster_summary(State(state): State<AppState>, req: Request) -> Response {
    let req_id = req_id_from(&req);
    match state.services.cluster_summary().await {
        Ok(res) => Json(res).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

pub(crate) fn req_id_from(req: &Request) -> String {
    req.extensions()
        .get::<RequestId>()
        .map_or_else(|| "unknown".to_owned(), |r| r.0.clone())
}

// UTF-8 filenames travel as ASCII hex. Both forms use the same service validator.
fn upload_name(headers: &HeaderMap) -> Option<String> {
    let mut names = headers
        .get_all("x-file-name")
        .iter()
        .chain(headers.get_all("x-file-name-hex").iter());
    let raw = names.next()?.to_str().ok()?;
    if names.next().is_some() {
        return None;
    }
    if headers.contains_key("x-file-name") {
        return Some(raw.to_owned());
    }
    if raw.len() > 510
        || !raw.len().is_multiple_of(2)
        || !raw.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = (0..raw.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&raw[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    String::from_utf8(bytes).ok()
}

#[test]
fn utf8_name_has_exactly_one_encoding() {
    let mut headers = HeaderMap::new();
    for invalid in ["ff", "1", "0g", "+1"] {
        headers.insert("x-file-name-hex", HeaderValue::from_static(invalid));
        assert!(upload_name(&headers).is_none());
    }
    headers.insert("x-file-name-hex", HeaderValue::from_static("c3a9"));
    assert_eq!(upload_name(&headers).as_deref(), Some("é"));
    headers.append("x-file-name", HeaderValue::from_static("other"));
    assert!(upload_name(&headers).is_none());
}
pub(crate) mod web;
