//! Typed domain error definitions for `meshdrive-core`.

use thiserror::Error;

/// Errors returned by foundational domain validation, configuration, and arithmetic operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// An identifier string failed strict UUIDv4 validation.
    #[error("invalid {kind} identifier: {reason}")]
    InvalidIdentifier {
        /// The domain entity name (e.g., `FileId`, `NodeId`).
        kind: &'static str,
        /// Reason validation failed.
        reason: &'static str,
    },

    /// A digest string or byte slice failed strict 32-byte BLAKE3 hex validation.
    #[error("invalid {kind} digest: {reason}")]
    InvalidDigest {
        /// The digest kind (`PlaintextDigest` or `PayloadDigest`).
        kind: &'static str,
        /// Reason validation failed.
        reason: &'static str,
    },

    /// A byte count could not be converted or exceeded persistence bounds.
    #[error("invalid byte count: {reason}")]
    InvalidByteCount {
        /// Reason conversion failed.
        reason: &'static str,
    },

    /// Checked arithmetic overflowed or underflowed.
    #[error("byte count arithmetic overflow")]
    ArithmeticOverflow,

    /// A replication factor was outside the supported range (`1..=5`).
    #[error("invalid replication factor {value}: must be between 1 and 5")]
    InvalidReplicationFactor {
        /// The rejected replication factor value.
        value: u16,
    },

    /// A chunk size violated production or testing bounds.
    #[error("invalid chunk size: {reason}")]
    InvalidChunkSize {
        /// Reason chunk size validation failed.
        reason: String,
    },

    /// A file manifest violated structural, ordering, or range invariants.
    #[error("invalid file manifest: {reason}")]
    InvalidManifest {
        /// Reason manifest validation failed.
        reason: String,
    },

    /// Configuration validation failed.
    #[error("invalid configuration: {reason}")]
    InvalidConfig {
        /// Reason configuration validation failed.
        reason: String,
    },

    /// Failed to parse TOML configuration.
    #[error("failed to parse TOML configuration: {0}")]
    ConfigParse(#[from] toml::de::Error),

    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
