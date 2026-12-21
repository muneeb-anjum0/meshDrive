//! Typed storage-node errors and sanitized HTTP error mapping.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use meshdrive_core::CoreError;
use meshdrive_protocol::{ErrorCode, ErrorResponse};
use meshdrive_storage::StorageError;

/// Internal storage-node error type.
#[derive(Debug)]
pub enum NodeError {
    /// Invalid client input or malformed headers.
    InvalidInput(String),
    /// Missing or invalid node bearer token.
    Unauthorized(String),
    /// Requested payload does not exist.
    NotFound(String),
    /// Conflicting immutable payload or identity mismatch.
    Conflict(String),
    /// Request body exceeded configured `max_payload_bytes`.
    PayloadTooLarge(String),
    /// Node storage quota or filesystem capacity exhausted.
    InsufficientCapacity(String),
    /// Stored payload failed integrity verification.
    IntegrityFailure(String),
    /// Request body stalled past `request_idle_timeout_secs`.
    RequestTimeout(String),
    /// Node is shutting down or concurrency limit reached.
    ServiceUnavailable(String),
    /// Internal I/O or lock error (details logged server-side only).
    Internal(String),
}

impl std::fmt::Display for NodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(m) => write!(f, "invalid input: {m}"),
            Self::Unauthorized(m) => write!(f, "unauthorized: {m}"),
            Self::NotFound(m) => write!(f, "not found: {m}"),
            Self::Conflict(m) => write!(f, "conflict: {m}"),
            Self::PayloadTooLarge(m) => write!(f, "payload too large: {m}"),
            Self::InsufficientCapacity(m) => write!(f, "insufficient capacity: {m}"),
            Self::IntegrityFailure(m) => write!(f, "integrity failure: {m}"),
            Self::RequestTimeout(m) => write!(f, "request timeout: {m}"),
            Self::ServiceUnavailable(m) => write!(f, "service unavailable: {m}"),
            Self::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}

impl std::error::Error for NodeError {}

impl From<CoreError> for NodeError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::InvalidIdentifier { .. }
            | CoreError::InvalidDigest { .. }
            | CoreError::InvalidByteCount { .. }
            | CoreError::InvalidReplicationFactor { .. }
            | CoreError::InvalidChunkSize { .. }
            | CoreError::InvalidConfig { .. }
            | CoreError::ConfigParse(_) => Self::InvalidInput(err.to_string()),
            CoreError::InvalidManifest { .. } => Self::IntegrityFailure(err.to_string()),
            CoreError::ArithmeticOverflow | CoreError::Io(_) => Self::Internal(err.to_string()),
        }
    }
}

impl From<StorageError> for NodeError {
    fn from(err: StorageError) -> Self {
        match err {
            StorageError::Core(c) => Self::from(c),
            StorageError::InvalidLength { .. } => Self::InvalidInput(err.to_string()),
            StorageError::PayloadTooLarge { .. } => Self::PayloadTooLarge(err.to_string()),
            StorageError::MissingPayload(_) => Self::NotFound("payload not found".to_owned()),
            StorageError::DigestMismatch { .. }
            | StorageError::PlaintextDigestMismatch { .. }
            | StorageError::FileDigestMismatch { .. }
            | StorageError::InvalidPayloadFormat { .. } => {
                Self::IntegrityFailure("stored payload failed integrity check".to_owned())
            }
            StorageError::ConflictingPayload(_) => {
                Self::Conflict("conflicting physical payload".to_owned())
            }
            StorageError::InvalidStorageRoot { .. }
            | StorageError::DestinationExists(_)
            | StorageError::DedupIndexLimitExceeded(_)
            | StorageError::FaultInjected(_)
            | StorageError::Io { .. } => Self::Internal("local storage error".to_owned()),
        }
    }
}

impl NodeError {
    /// Maps this error into an HTTP status code, [`ErrorCode`], and safe message.
    #[must_use]
    pub fn to_http_parts(&self) -> (StatusCode, ErrorCode, String) {
        match self {
            Self::InvalidInput(m) => (StatusCode::BAD_REQUEST, ErrorCode::InvalidInput, m.clone()),
            Self::Unauthorized(m) => (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized, m.clone()),
            Self::NotFound(m) => (StatusCode::NOT_FOUND, ErrorCode::NotFound, m.clone()),
            Self::Conflict(m) => (StatusCode::CONFLICT, ErrorCode::Conflict, m.clone()),
            Self::PayloadTooLarge(m) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorCode::PayloadTooLarge,
                m.clone(),
            ),
            Self::InsufficientCapacity(m) => (
                StatusCode::INSUFFICIENT_STORAGE,
                ErrorCode::InsufficientCapacity,
                m.clone(),
            ),
            Self::IntegrityFailure(m) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                ErrorCode::ChunkIntegrityFailure,
                m.clone(),
            ),
            Self::RequestTimeout(m) => (
                StatusCode::REQUEST_TIMEOUT,
                ErrorCode::RequestTimeout,
                m.clone(),
            ),
            Self::ServiceUnavailable(m) => (
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::ServiceUnavailable,
                m.clone(),
            ),
            Self::Internal(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::InternalError,
                "internal storage-node error".to_owned(),
            ),
        }
    }

    /// Converts this error into a sanitized JSON HTTP response with `x-request-id`.
    #[must_use]
    pub fn into_response_with_id(self, request_id: &str) -> Response {
        let (status, code, message) = self.to_http_parts();
        let body = ErrorResponse::new(code, message, request_id);
        let mut resp = (status, Json(body)).into_response();
        if let Ok(val) = axum::http::HeaderValue::from_str(request_id) {
            resp.headers_mut().insert("x-request-id", val);
        }
        resp
    }
}
