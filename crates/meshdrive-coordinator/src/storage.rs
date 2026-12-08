//! Bounded async-to-blocking adapter over Phase 2's [`LocalPayloadStore`].
//!
//! All blocking filesystem I/O runs on Tokio's blocking pool gated by a [`Semaphore`].
//! Future Phase 4 will replace or extend this adapter with remote storage-node HTTP calls.

use std::io::Cursor;
use std::sync::Arc;

use meshdrive_core::{ByteCount, ChunkGenerationId, PayloadDigest};
use meshdrive_storage::{
    LocalPayloadStore, PayloadMetadata, PutOutcome, decode_dev_payload, encode_dev_payload,
};
use tokio::sync::Semaphore;

use crate::error::CoordinatorError;

/// Coordinator adapter over [`LocalPayloadStore`] with bounded blocking concurrency.
#[derive(Debug, Clone)]
pub struct LocalPayloadAdapter {
    store: Arc<LocalPayloadStore>,
    blocking_permits: Arc<Semaphore>,
}

impl LocalPayloadAdapter {
    /// Wraps `store` with a `max_blocking_tasks` concurrency bound.
    #[must_use]
    pub fn new(store: LocalPayloadStore, max_blocking_tasks: usize) -> Self {
        Self {
            store: Arc::new(store),
            blocking_permits: Arc::new(Semaphore::new(max_blocking_tasks.max(1))),
        }
    }

    /// Encodes plaintext into the Phase 2 `MDDEV01\0` development payload and persists it
    /// atomically via `spawn_blocking`.
    pub async fn put_dev_chunk(
        &self,
        gen_id: ChunkGenerationId,
        plaintext: Vec<u8>,
    ) -> Result<(PayloadDigest, ByteCount, PutOutcome), CoordinatorError> {
        let permit = self
            .blocking_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| {
                CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
            })?;
        let store = Arc::clone(&self.store);

        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let encoded = encode_dev_payload(&plaintext);
            let payload_len = ByteCount::new(encoded.len() as u64);
            let payload_digest = meshdrive_core::hash_payload(&encoded);
            let outcome =
                store.put_immutable(gen_id, payload_len, payload_digest, Cursor::new(&encoded))?;
            Ok((payload_digest, payload_len, outcome))
        })
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "blocking storage task panicked");
            CoordinatorError::Internal("storage task failed".to_owned())
        })?
    }

    /// Reads, verifies, and decodes a `MDDEV01\0` payload into plaintext bytes.
    pub async fn get_verified_dev_chunk(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<Vec<u8>, CoordinatorError> {
        let permit = self
            .blocking_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| {
                CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
            })?;
        let store = Arc::clone(&self.store);

        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let raw = store.get_verified(gen_id, expected_len, expected_digest)?;
            let plaintext = decode_dev_payload(&raw)?;
            Ok(plaintext.to_vec())
        })
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "blocking read task panicked");
            CoordinatorError::Internal("storage read task failed".to_owned())
        })?
    }

    /// Verifies persisted payload length and `PayloadDigest` without buffering full plaintext.
    pub async fn verify_payload(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<(), CoordinatorError> {
        let permit = self
            .blocking_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| {
                CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
            })?;
        let store = Arc::clone(&self.store);

        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            store.verify(gen_id, expected_len, expected_digest)?;
            Ok(())
        })
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "blocking verify task panicked");
            CoordinatorError::Internal("storage verify task failed".to_owned())
        })?
    }

    /// Inspects payload metadata on disk.
    pub async fn inspect_payload(
        &self,
        gen_id: ChunkGenerationId,
    ) -> Result<PayloadMetadata, CoordinatorError> {
        let permit = self
            .blocking_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| {
                CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
            })?;
        let store = Arc::clone(&self.store);

        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            Ok(store.inspect(gen_id)?)
        })
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "blocking inspect task panicked");
            CoordinatorError::Internal("storage inspect task failed".to_owned())
        })?
    }
}
