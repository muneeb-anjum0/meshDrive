//! Foundational domain primitives, configuration, logging, and error types for MeshDrive.

pub mod capacity;
pub mod chunking;
pub mod config;
pub mod digest;
pub mod error;
pub mod hashing;
pub mod identity;
pub mod logging;
pub mod manifest;
pub mod replication;

pub use capacity::ByteCount;
pub use chunking::{ChunkSize, ChunkSlice, stream_chunks};
pub use config::{FoundationConfig, LogLevel, SecretString};
pub use digest::{PayloadDigest, PlaintextDigest};
pub use error::CoreError;
pub use hashing::{
    IncrementalPlaintextHasher, hash_payload, hash_plaintext_chunk, hash_plaintext_reader,
};
pub use identity::{ChunkGenerationId, ChunkId, FileId, NodeId, UploadId};
pub use logging::init_logging;
pub use manifest::{FileManifest, FileManifestBuilder, MAX_MANIFEST_ENTRIES, ManifestEntry};
pub use replication::ReplicationFactor;
