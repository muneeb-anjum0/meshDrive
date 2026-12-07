//! Package boundary for MeshDrive's local immutable chunk storage engine.
//!
//! Implementation is scheduled for Phase 2 (streaming chunking, BLAKE3 hashing,
//! atomic no-replace `hard_link` publication, and integrity verification).

use thiserror::Error;

/// Placeholder error boundary for local storage operations introduced in Phase 2.
#[derive(Debug, Error)]
pub enum StorageError {
    /// Underlying core domain error.
    #[error(transparent)]
    Core(#[from] meshdrive_core::CoreError),
}
