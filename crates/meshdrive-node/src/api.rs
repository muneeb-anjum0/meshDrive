//! Storage-node Axum router, authentication middleware, and `/internal/v1/` handlers.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use meshdrive_core::{ByteCount, ChunkGenerationId, NodeId, PayloadDigest, hash_payload};
use meshdrive_protocol::{
    CURRENT_PROTOCOL_VERSION, HealthResponse, NodeHealthResponse, NodeIdentityResponse,
    NodePayloadVerificationStatus, PayloadVerificationResponse, PayloadVerifyRequest,
    PayloadWriteResponse,
};
use meshdrive_storage::{LocalPayloadStore, PutOutcome, StorageError};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::auth::NodeCredentialVerifier;
use crate::capacity::QuotaManager;
use crate::error::NodeError;
use crate::identity::NodeLifecycleController;

/// Shared storage-node HTTP state.
#[derive(Clone)]
pub struct NodeAppState {
    /// TLS-only opaque storage namespace.
    pub secure: bool,
    /// Persistent node identity.
    pub node_id: NodeId,
    /// Human-readable node name.
    pub node_name: String,
    /// Node credential verifier.
    pub auth: NodeCredentialVerifier,
    /// Readiness flag.
    pub ready: Arc<AtomicBool>,
    /// Lifecycle and lock controller.
    pub lifecycle: Arc<NodeLifecycleController>,
    /// Underlying immutable payload store.
    pub store: Arc<LocalPayloadStore>,
    /// Local quota and filesystem capacity manager.
    pub quota: Arc<QuotaManager>,
    /// Write concurrency semaphore.
    pub write_permits: Arc<Semaphore>,
    /// Read concurrency semaphore.
    pub read_permits: Arc<Semaphore>,
    /// Blocking task concurrency semaphore.
    pub blocking_permits: Arc<Semaphore>,
    /// Maximum accepted payload size in bytes.
    pub max_payload_bytes: u64,
    /// Body idle timeout.
    pub request_idle_timeout: Duration,
    /// Process start time for uptime reporting.
    pub started_at: Instant,
    /// Active write counter.
    pub active_writes: Arc<AtomicUsize>,
    /// Active read counter.
    pub active_reads: Arc<AtomicUsize>,
}

#[derive(Clone, Debug)]
struct RequestId(String);

/// Builds the storage-node Axum router.
pub fn build_node_router(state: NodeAppState) -> Router {
    let internal_v1 = Router::new()
        .route("/identity", get(get_identity))
        .route("/health", get(get_internal_health))
        .route("/capacity", get(get_capacity))
        .route(
            "/chunks/{generation_id}",
            put(put_chunk).get(get_chunk).head(head_chunk),
        )
        .route("/chunks/{generation_id}/verify", post(verify_chunk))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_node_auth_and_ready,
        ));

    Router::new()
        .route("/health", get(public_health))
        .route("/ready", get(public_ready))
        .nest("/internal/v1", internal_v1)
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

async fn require_node_auth_and_ready(
    State(state): State<NodeAppState>,
    req: Request,
    next: Next,
) -> Response {
    let req_id = req_id_from(&req);
    if !state.ready.load(Ordering::Acquire) {
        return NodeError::ServiceUnavailable("storage node is not ready".to_owned())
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
    let identity = state.node_id.to_string();
    if req
        .headers()
        .get_all("x-meshdrive-node-id")
        .iter()
        .any(|value| value != identity.as_str())
    {
        return NodeError::Conflict("unexpected storage node identity".into())
            .into_response_with_id(&req_id);
    }
    let mut response = next.run(req).await;
    if let Ok(value) = HeaderValue::from_str(&identity) {
        response.headers_mut().insert("x-meshdrive-node-id", value);
    }
    response
}

async fn public_health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_owned(),
        protocol_version: CURRENT_PROTOCOL_VERSION.as_u16(),
    })
}

async fn public_ready(State(state): State<NodeAppState>) -> Response {
    if state.ready.load(Ordering::Acquire) {
        (StatusCode::OK, Json(serde_json::json!({ "ready": true }))).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "ready": false })),
        )
            .into_response()
    }
}

async fn get_identity(State(state): State<NodeAppState>) -> Json<NodeIdentityResponse> {
    Json(NodeIdentityResponse {
        node_id: state.node_id,
        node_name: state.node_name.clone(),
        protocol_version: CURRENT_PROTOCOL_VERSION.as_u16(),
        supported_payload_formats: vec![
            if state.secure {
                "mdch_xchacha20poly1305_v1"
            } else {
                "development_plaintext_v1"
            }
            .to_owned(),
        ],
    })
}

async fn get_internal_health(State(state): State<NodeAppState>) -> Json<NodeHealthResponse> {
    Json(NodeHealthResponse {
        node_id: state.node_id,
        status: "ok".to_owned(),
        protocol_version: CURRENT_PROTOCOL_VERSION.as_u16(),
        uptime_secs: state.started_at.elapsed().as_secs(),
        active_writes: state.active_writes.load(Ordering::Acquire),
        active_reads: state.active_reads.load(Ordering::Acquire),
    })
}

async fn get_capacity(State(state): State<NodeAppState>, req: Request) -> Response {
    let req_id = req_id_from(&req);
    match state.quota.snapshot() {
        Ok(cap) => Json(cap).into_response(),
        Err(err) => err.into_response_with_id(&req_id),
    }
}

async fn put_chunk(
    State(state): State<NodeAppState>,
    Path(raw_gen_id): Path<String>,
    headers: HeaderMap,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let _op_guard = match state.lifecycle.try_enter() {
        Ok(g) => g,
        Err(e) => return e.into_response_with_id(&req_id),
    };

    let gen_id: ChunkGenerationId = match raw_gen_id.parse() {
        Ok(id) => id,
        Err(e) => return NodeError::from(e).into_response_with_id(&req_id),
    };

    let expected_len = match headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
    {
        Some(len) => len,
        None => {
            return NodeError::InvalidInput("missing or invalid Content-Length header".to_owned())
                .into_response_with_id(&req_id);
        }
    };

    if expected_len == 0 {
        return NodeError::InvalidInput("empty physical payload".into())
            .into_response_with_id(&req_id);
    }
    if expected_len > state.max_payload_bytes {
        return NodeError::PayloadTooLarge(format!(
            "payload length {expected_len} exceeds max_payload_bytes {}",
            state.max_payload_bytes
        ))
        .into_response_with_id(&req_id);
    }

    let expected_digest: PayloadDigest = match headers
        .get("x-meshdrive-payload-digest")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
    {
        Some(d) => d,
        None => {
            return NodeError::InvalidInput(
                "missing or invalid X-MeshDrive-Payload-Digest header".to_owned(),
            )
            .into_response_with_id(&req_id);
        }
    };

    let _write_permit = match state.write_permits.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => {
            return NodeError::ServiceUnavailable(
                "node write concurrency limit reached".to_owned(),
            )
            .into_response_with_id(&req_id);
        }
    };

    let reservation = state.quota.try_reserve(expected_len);

    state.active_writes.fetch_add(1, Ordering::AcqRel);
    let _active_guard = ActiveCounterGuard(&state.active_writes);

    let mut body_stream = req.into_body().into_data_stream();
    let mut buf = Vec::with_capacity(usize::try_from(expected_len).unwrap_or(0));
    let mut idle_deadline = tokio::time::Instant::now() + state.request_idle_timeout;

    loop {
        let frame_opt = tokio::select! {
            res = body_stream.next() => res,
            () = tokio::time::sleep_until(idle_deadline) => {
                return NodeError::RequestTimeout("node write stalled before idle timeout".to_owned())
                    .into_response_with_id(&req_id);
            }
        };
        let Some(frame_res) = frame_opt else {
            break;
        };
        let frame = match frame_res {
            Ok(f) => f,
            Err(e) => {
                return NodeError::InvalidInput(format!("request body stream error: {e}"))
                    .into_response_with_id(&req_id);
            }
        };
        if frame.is_empty() {
            continue;
        }
        idle_deadline = tokio::time::Instant::now() + state.request_idle_timeout;
        if buf.len().saturating_add(frame.len()) > usize::try_from(expected_len).unwrap_or(0) {
            return NodeError::InvalidInput(
                "request body exceeded declared Content-Length".to_owned(),
            )
            .into_response_with_id(&req_id);
        }
        buf.extend_from_slice(&frame);
    }

    if buf.len() as u64 != expected_len {
        return NodeError::InvalidInput(format!(
            "request body length {} did not match Content-Length {}",
            buf.len(),
            expected_len
        ))
        .into_response_with_id(&req_id);
    }

    if hash_payload(&buf) != expected_digest {
        return NodeError::InvalidInput(
            "payload body did not match X-MeshDrive-Payload-Digest".to_owned(),
        )
        .into_response_with_id(&req_id);
    }

    let blocking_permit = match state.blocking_permits.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => {
            return NodeError::ServiceUnavailable("node storage shutting down".to_owned())
                .into_response_with_id(&req_id);
        }
    };

    let store = Arc::clone(&state.store);
    let payload_len = ByteCount::new(expected_len);
    let put_res = tokio::task::spawn_blocking(move || {
        let _bp = blocking_permit;
        let _operation = _op_guard;
        let _permit = _write_permit;
        let reservation = match reservation {
            Ok(r) => r,
            Err(err) => {
                // A retry of an already durable generation consumes no quota.
                return match store.verify_durable(gen_id, payload_len, expected_digest) {
                    Ok(()) => Ok(PutOutcome::AlreadyPresent),
                    Err(
                        StorageError::InvalidLength { .. } | StorageError::DigestMismatch { .. },
                    ) => Err(NodeError::Conflict(
                        "generation already contains different bytes".into(),
                    )),
                    Err(_) => Err(err),
                };
            }
        };
        let result = store
            .put_immutable(gen_id, payload_len, expected_digest, Cursor::new(&buf))
            .map_err(NodeError::from);
        match &result {
            Ok(PutOutcome::Created) => reservation.commit_created(expected_len),
            Ok(PutOutcome::AlreadyPresent) => reservation.commit_duplicate(),
            Err(NodeError::Internal(_)) => reservation.commit_ambiguous(),
            Err(_) => {}
        }
        result
    })
    .await;

    match put_res {
        Ok(Ok(PutOutcome::Created)) => (
            StatusCode::CREATED,
            Json(PayloadWriteResponse {
                generation_id: gen_id,
                payload_length: payload_len,
                payload_digest: expected_digest,
                created: true,
            }),
        )
            .into_response(),
        Ok(Ok(PutOutcome::AlreadyPresent)) => (
            StatusCode::OK,
            Json(PayloadWriteResponse {
                generation_id: gen_id,
                payload_length: payload_len,
                payload_digest: expected_digest,
                created: false,
            }),
        )
            .into_response(),
        Ok(Err(e)) => e.into_response_with_id(&req_id),
        Err(e) => {
            tracing::error!(error = %e, "blocking node write task panicked");

            NodeError::Internal("storage write task failed".to_owned())
                .into_response_with_id(&req_id)
        }
    }
}

async fn get_chunk(
    State(state): State<NodeAppState>,
    Path(raw_gen_id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let _op_guard = match state.lifecycle.try_enter() {
        Ok(g) => g,
        Err(e) => return e.into_response_with_id(&req_id),
    };
    let gen_id: ChunkGenerationId = match raw_gen_id.parse() {
        Ok(id) => id,
        Err(e) => return NodeError::from(e).into_response_with_id(&req_id),
    };

    let _read_permit = match state.read_permits.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => {
            return NodeError::ServiceUnavailable("node read concurrency limit reached".to_owned())
                .into_response_with_id(&req_id);
        }
    };
    state.active_reads.fetch_add(1, Ordering::AcqRel);
    let _active_guard = ActiveCounterGuard(&state.active_reads);

    let blocking_permit = match state.blocking_permits.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => {
            return NodeError::ServiceUnavailable("node storage shutting down".to_owned())
                .into_response_with_id(&req_id);
        }
    };

    let store = Arc::clone(&state.store);
    let read_res = tokio::task::spawn_blocking(move || {
        let _bp = blocking_permit;
        let _operation = _op_guard;
        let meta = store.inspect(gen_id)?;
        let bytes = store.get_verified(gen_id, meta.length, meta.digest)?;
        Ok::<_, StorageError>((meta, bytes))
    })
    .await;

    match read_res {
        Ok(Ok((meta, bytes))) => {
            let mut resp = Response::new(Body::from(bytes));
            *resp.status_mut() = StatusCode::OK;
            let headers = resp.headers_mut();
            if let Ok(len) = HeaderValue::from_str(&meta.length.as_u64().to_string()) {
                headers.insert(header::CONTENT_LENGTH, len);
            }
            if let Ok(dig) = HeaderValue::from_str(&meta.digest.to_string()) {
                headers.insert("x-meshdrive-payload-digest", dig);
            }
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            resp
        }
        Ok(Err(e)) => NodeError::from(e).into_response_with_id(&req_id),
        Err(e) => {
            tracing::error!(error = %e, "blocking node read task panicked");
            NodeError::Internal("storage read task failed".to_owned())
                .into_response_with_id(&req_id)
        }
    }
}

async fn head_chunk(
    State(state): State<NodeAppState>,
    Path(raw_gen_id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let _op_guard = match state.lifecycle.try_enter() {
        Ok(g) => g,
        Err(e) => return e.into_response_with_id(&req_id),
    };
    let gen_id: ChunkGenerationId = match raw_gen_id.parse() {
        Ok(id) => id,
        Err(e) => return NodeError::from(e).into_response_with_id(&req_id),
    };

    let blocking_permit = match state.blocking_permits.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => {
            return NodeError::ServiceUnavailable("node storage shutting down".to_owned())
                .into_response_with_id(&req_id);
        }
    };

    let store = Arc::clone(&state.store);
    let res = tokio::task::spawn_blocking(move || {
        let _bp = blocking_permit;
        let _operation = _op_guard;
        let path = store.layout().payload_path(gen_id);
        std::fs::symlink_metadata(path)
    })
    .await;

    match res {
        Ok(Ok(meta)) if meta.is_file() => {
            let mut resp = Response::new(Body::empty());
            *resp.status_mut() = StatusCode::OK;
            if let Ok(len) = HeaderValue::from_str(&meta.len().to_string()) {
                resp.headers_mut().insert(header::CONTENT_LENGTH, len);
            }
            resp
        }
        Ok(Ok(_)) => NodeError::IntegrityFailure("payload path is not a regular file".to_owned())
            .into_response_with_id(&req_id),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            NodeError::NotFound("payload not found".to_owned()).into_response_with_id(&req_id)
        }
        Ok(Err(e)) => {
            tracing::error!(error = %e, "HEAD inspect failed");
            NodeError::Internal("failed to inspect payload".to_owned())
                .into_response_with_id(&req_id)
        }
        Err(_) => {
            NodeError::Internal("inspect task failed".to_owned()).into_response_with_id(&req_id)
        }
    }
}

async fn verify_chunk(
    State(state): State<NodeAppState>,
    Path(raw_gen_id): Path<String>,
    req: Request,
) -> Response {
    let req_id = req_id_from(&req);
    let _op_guard = match state.lifecycle.try_enter() {
        Ok(g) => g,
        Err(e) => return e.into_response_with_id(&req_id),
    };
    let gen_id: ChunkGenerationId = match raw_gen_id.parse() {
        Ok(id) => id,
        Err(e) => return NodeError::from(e).into_response_with_id(&req_id),
    };

    let bytes = match tokio::time::timeout(
        state.request_idle_timeout,
        axum::body::to_bytes(req.into_body(), 4096),
    )
    .await
    {
        Ok(Ok(b)) => b,
        Err(_) => {
            return NodeError::RequestTimeout("verification request timed out".into())
                .into_response_with_id(&req_id);
        }
        Ok(Err(_)) => {
            return NodeError::InvalidInput("invalid or oversized verify request body".to_owned())
                .into_response_with_id(&req_id);
        }
    };
    let verify_req: PayloadVerifyRequest = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => {
            return NodeError::InvalidInput("malformed verify request JSON".to_owned())
                .into_response_with_id(&req_id);
        }
    };

    let blocking_permit = match state.blocking_permits.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => {
            return NodeError::ServiceUnavailable("node storage shutting down".to_owned())
                .into_response_with_id(&req_id);
        }
    };

    let store = Arc::clone(&state.store);
    let res = tokio::task::spawn_blocking(move || {
        let _bp = blocking_permit;
        let _operation = _op_guard;
        match store.verify_durable(
            gen_id,
            verify_req.expected_length,
            verify_req.expected_digest,
        ) {
            Ok(()) => PayloadVerificationResponse {
                generation_id: gen_id,
                status: NodePayloadVerificationStatus::Valid,
                observed_length: Some(verify_req.expected_length),
                observed_digest: Some(verify_req.expected_digest),
                message: "payload length and BLAKE3 digest verified".to_owned(),
            },
            Err(StorageError::MissingPayload(_)) => PayloadVerificationResponse {
                generation_id: gen_id,
                status: NodePayloadVerificationStatus::Missing,
                observed_length: None,
                observed_digest: None,
                message: "payload file is missing".to_owned(),
            },
            Err(StorageError::InvalidLength { actual, .. }) => PayloadVerificationResponse {
                generation_id: gen_id,
                status: NodePayloadVerificationStatus::LengthMismatch,
                observed_length: Some(actual),
                observed_digest: None,
                message: "payload length mismatch".to_owned(),
            },
            Err(StorageError::DigestMismatch { actual, .. }) => PayloadVerificationResponse {
                generation_id: gen_id,
                status: NodePayloadVerificationStatus::DigestMismatch,
                observed_length: Some(verify_req.expected_length),
                observed_digest: Some(actual),
                message: "payload BLAKE3 digest mismatch".to_owned(),
            },
            Err(StorageError::InvalidStorageRoot { .. }) => PayloadVerificationResponse {
                generation_id: gen_id,
                status: NodePayloadVerificationStatus::InvalidObject,
                observed_length: None,
                observed_digest: None,
                message: "invalid payload filesystem object".to_owned(),
            },
            Err(_) => PayloadVerificationResponse {
                generation_id: gen_id,
                status: NodePayloadVerificationStatus::IoError,
                observed_length: None,
                observed_digest: None,
                message: "I/O error during payload verification".to_owned(),
            },
        }
    })
    .await;

    match res {
        Ok(body) => Json(body).into_response(),
        Err(_) => {
            NodeError::Internal("verify task failed".to_owned()).into_response_with_id(&req_id)
        }
    }
}

fn req_id_from(req: &Request) -> String {
    req.extensions()
        .get::<RequestId>()
        .map_or_else(|| "unknown".to_owned(), |r| r.0.clone())
}

struct ActiveCounterGuard<'a>(&'a AtomicUsize);

impl Drop for ActiveCounterGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
