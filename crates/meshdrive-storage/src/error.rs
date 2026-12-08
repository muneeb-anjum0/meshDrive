//! Typed error definitions for `meshdrive-storage`.

use std::path::PathBuf;

use meshdrive_core::{ByteCount, ChunkGenerationId, CoreError, PayloadDigest, PlaintextDigest};
use thiserror::Error;

/// Errors returned by local immutable payload storage, verification, and reconstruction.
#[derive(Debug, Error)]
pub enum StorageError {
    /// Core domain validation or arithmetic error.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// The configured storage root is invalid or unsafe.
    #[error("invalid storage root: {reason}")]
    InvalidStorageRoot {
        /// Reason the storage root was rejected.
        reason: String,
    },

    /// Payload stream length did not match the declared expected length.
    #[error("invalid payload length: expected {expected}, got {actual}")]
    InvalidLength {
        /// Expected byte count.
        expected: ByteCount,
        /// Actual observed byte count.
        actual: ByteCount,
    },

    /// Payload exceeded the configured maximum payload size.
    #[error("payload size {actual} exceeds maximum allowed {max}")]
    PayloadTooLarge {
        /// Configured maximum payload size.
        max: ByteCount,
        /// Actual or declared size.
        actual: ByteCount,
    },

    /// Encrypted/opaque payload BLAKE3 digest did not match expected metadata.
    #[error("payload digest mismatch: expected {expected}, got {actual}")]
    DigestMismatch {
        /// Expected payload digest.
        expected: PayloadDigest,
        /// Actual computed digest.
        actual: PayloadDigest,
    },

    /// Decoded plaintext chunk digest did not match manifest metadata.
    #[error("plaintext chunk digest mismatch: expected {expected}, got {actual}")]
    PlaintextDigestMismatch {
        /// Expected plaintext digest.
        expected: PlaintextDigest,
        /// Actual computed digest.
        actual: PlaintextDigest,
    },

    /// Reconstructed whole-file digest did not match manifest metadata.
    #[error("reconstructed file digest mismatch: expected {expected}, got {actual}")]
    FileDigestMismatch {
        /// Expected file digest.
        expected: PlaintextDigest,
        /// Actual computed file digest.
        actual: PlaintextDigest,
    },

    /// Requested physical generation was not found on disk.
    #[error("missing physical payload for generation {0}")]
    MissingPayload(ChunkGenerationId),

    /// A physical generation already exists with different bytes/digest.
    #[error("conflicting payload already published for generation {0}")]
    ConflictingPayload(ChunkGenerationId),

    /// Development payload envelope header was invalid or corrupted.
    #[error("invalid development payload format: {reason}")]
    InvalidPayloadFormat {
        /// Reason decoding failed.
        reason: &'static str,
    },

    /// Output destination already exists (no-overwrite policy).
    #[error("destination path already exists: {}", .0.display())]
    DestinationExists(PathBuf),

    /// In-memory deduplication index reached its configured session capacity.
    #[error("development deduplication index limit ({0} entries) exceeded")]
    DedupIndexLimitExceeded(usize),

    /// Test-only injected fault at a storage boundary.
    #[error("injected fault at {0}")]
    FaultInjected(&'static str),

    /// Underlying filesystem I/O error.
    #[error("storage I/O error ({context}): {source}")]
    Io {
        /// Operation context.
        context: &'static str,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
}
