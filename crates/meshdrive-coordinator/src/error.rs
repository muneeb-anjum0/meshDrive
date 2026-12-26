//! Typed coordinator errors and sanitized HTTP error mapping.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use meshdrive_core::CoreError;
use meshdrive_protocol::{ErrorCode, ErrorResponse};
use meshdrive_storage::StorageError;

/// Internal coordinator error type.
///
/// Raw database errors, absolute filesystem paths, and secret material are never
/// serialized into client-facing HTTP responses.
#[derive(Debug)]
pub enum CoordinatorError {
    /// Invalid client input (filename, pagination, headers, size mismatch).
    InvalidInput(String),
    /// Insufficient distinct storage destinations.
    InsufficientReplicas,
    /// Missing or invalid bearer token.
    Unauthorized(String),
    /// Requested file or upload does not exist.
    NotFound(String),
    /// Conflict (e.g., duplicate active filename or non-matching resource state).
    Conflict(String),
    /// Idempotency key reused with conflicting metadata or while upload is in progress.
    IdempotencyConflict(String),
    /// Request body exceeded configured upload or metadata limits.
    PayloadTooLarge(String),
    /// Client upload stalled past the configured idle timeout.
    RequestTimeout(String),
    /// Stored chunk or manifest failed cryptographic/structural verification.
    IntegrityFailure(String),
    /// Service not ready or concurrency limit reached.
    ServiceUnavailable(String),
    /// Internal database, lock, or storage failure (details logged server-side only).
    Internal(String),
}

impl std::fmt::Display for CoordinatorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InsufficientReplicas => write!(f, "insufficient eligible replicas"),
            Self::InvalidInput(m) => write!(f, "invalid input: {m}"),
            Self::Unauthorized(m) => write!(f, "unauthorized: {m}"),
            Self::NotFound(m) => write!(f, "not found: {m}"),
            Self::Conflict(m) => write!(f, "conflict: {m}"),
            Self::IdempotencyConflict(m) => write!(f, "idempotency conflict: {m}"),
            Self::PayloadTooLarge(m) => write!(f, "payload too large: {m}"),
            Self::RequestTimeout(m) => write!(f, "request timeout: {m}"),
            Self::IntegrityFailure(m) => write!(f, "integrity failure: {m}"),
            Self::ServiceUnavailable(m) => write!(f, "service unavailable: {m}"),
            Self::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}

impl std::error::Error for CoordinatorError {}

impl From<CoreError> for CoordinatorError {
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

impl From<StorageError> for CoordinatorError {
    fn from(err: StorageError) -> Self {
        match err {
            StorageError::Core(c) => Self::from(c),
            StorageError::InvalidLength { .. } => Self::InvalidInput(err.to_string()),
            StorageError::PayloadTooLarge { .. } => Self::PayloadTooLarge(err.to_string()),
            StorageError::DigestMismatch { .. }
            | StorageError::PlaintextDigestMismatch { .. }
            | StorageError::FileDigestMismatch { .. }
            | StorageError::InvalidPayloadFormat { .. }
            | StorageError::MissingPayload(_) => {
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

impl From<sqlx::Error> for CoordinatorError {
    fn from(err: sqlx::Error) -> Self {
        tracing::error!(error = %err, "database error");
        Self::Internal("metadata database error".to_owned())
    }
}

impl CoordinatorError {
    /// Maps this error into an HTTP status code, machine-readable [`ErrorCode`], and safe message.
    #[must_use]
    pub fn to_http_parts(&self) -> (StatusCode, ErrorCode, String) {
        match self {
            Self::InsufficientReplicas => (
                StatusCode::INSUFFICIENT_STORAGE,
                ErrorCode::InsufficientReplicas,
                "insufficient eligible replicas".into(),
            ),
            Self::InvalidInput(m) => (StatusCode::BAD_REQUEST, ErrorCode::InvalidInput, m.clone()),
            Self::Unauthorized(m) => (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized, m.clone()),
            Self::NotFound(m) => (StatusCode::NOT_FOUND, ErrorCode::NotFound, m.clone()),
            Self::Conflict(m) => (StatusCode::CONFLICT, ErrorCode::Conflict, m.clone()),
            Self::IdempotencyConflict(m) => (
                StatusCode::CONFLICT,
                ErrorCode::IdempotencyConflict,
                m.clone(),
            ),
            Self::PayloadTooLarge(m) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorCode::PayloadTooLarge,
                m.clone(),
            ),
            Self::RequestTimeout(m) => (
                StatusCode::REQUEST_TIMEOUT,
                ErrorCode::RequestTimeout,
                m.clone(),
            ),
            Self::IntegrityFailure(m) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::ChunkIntegrityFailure,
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
                "an internal error occurred".to_owned(),
            ),
        }
    }

    /// Converts into an Axum HTTP response with the provided `request_id`.
    #[must_use]
    pub fn into_response_with_id(self, request_id: &str) -> Response {
        let (status, code, message) = self.to_http_parts();
        (status, Json(ErrorResponse::new(code, message, request_id))).into_response()
    }
}

impl IntoResponse for CoordinatorError {
    fn into_response(self) -> Response {
        self.into_response_with_id("unknown")
    }
}
