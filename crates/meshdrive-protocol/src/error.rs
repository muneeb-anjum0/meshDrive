//! Structured machine-readable API error contract.

use serde::{Deserialize, Serialize};

/// Stable machine-readable error codes shared between Coordinator, CLI, and Web UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// Client supplied invalid parameters or malformed input.
    InvalidInput,
    /// Missing or invalid authentication credentials.
    Unauthorized,
    /// Requested resource does not exist.
    NotFound,
    /// Resource conflict (e.g., duplicate active filename or chunk payload mismatch).
    Conflict,
    /// Idempotency key reused with conflicting parameters or while still in progress.
    IdempotencyConflict,
    /// Not enough eligible healthy nodes to satisfy replication policy.
    InsufficientReplicas,
    /// Node or cluster storage quota exhausted.
    InsufficientCapacity,
    /// Cryptographic or digest integrity check failed.
    IntegrityError,
    /// Stored chunk payload failed integrity verification.
    ChunkIntegrityFailure,
    /// Request body exceeded configured limits.
    PayloadTooLarge,
    /// Client request stalled or timed out.
    RequestTimeout,
    /// Required node or coordinator dependency is unavailable.
    Unavailable,
    /// Service is not yet ready to accept requests.
    ServiceUnavailable,
    /// Unexpected internal error (details redacted from client response).
    InternalError,
}

/// Inner error payload returned in all non-2xx JSON responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    /// Machine-readable error code.
    pub code: ErrorCode,
    /// Human-readable message without internal paths or secrets.
    pub message: String,
    /// Correlation request identifier.
    pub request_id: String,
}

/// Top-level JSON error envelope (`{ "error": { ... } }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// Structured error detail.
    pub error: ErrorDetail,
}

impl ErrorResponse {
    /// Constructs a new structured [`ErrorResponse`].
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>, request_id: impl Into<String>) -> Self {
        Self {
            error: ErrorDetail {
                code,
                message: message.into(),
                request_id: request_id.into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn error_response_serializes_screaming_snake_case() {
        let resp = ErrorResponse::new(
            ErrorCode::InsufficientReplicas,
            "Upload cannot satisfy replication policy.",
            "req-123",
        );
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"INSUFFICIENT_REPLICAS\""));
        let decoded: ErrorResponse = serde_json::from_str(&json).unwrap();
        assert_eq!(resp, decoded);
    }
}
