//! Foundational domain primitives, configuration, logging, and error types for MeshDrive.

pub mod capacity;
pub mod config;
pub mod digest;
pub mod error;
pub mod identity;
pub mod logging;
pub mod replication;

pub use capacity::ByteCount;
pub use config::{FoundationConfig, LogLevel, SecretString};
pub use digest::{PayloadDigest, PlaintextDigest};
pub use error::CoreError;
pub use identity::{ChunkGenerationId, ChunkId, FileId, NodeId, UploadId};
pub use logging::init_logging;
pub use replication::ReplicationFactor;
