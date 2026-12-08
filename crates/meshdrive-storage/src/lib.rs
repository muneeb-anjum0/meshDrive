//! Local immutable chunk storage engine, integrity verification, and Phase 2 development
//! ingest/reconstruction adapter.

pub mod development;
pub mod error;
pub mod layout;
pub mod store;

pub use development::{
    CanonicalDevChunk, DEV_PAYLOAD_HEADER_LEN, DEV_PAYLOAD_MAGIC, DevDeduplicationIndex,
    IngestResult, LocalDevEngine, decode_dev_payload, encode_dev_payload,
};
pub use error::StorageError;
pub use layout::{StorageLayout, StorageNamespace};
pub use store::{FaultPoint, LocalPayloadStore, PayloadMetadata, PutOutcome};
