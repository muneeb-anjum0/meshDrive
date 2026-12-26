//! Transport-independent physical payload boundary and bounded local storage adapter.
//!
//! [`PayloadTransport`] separates physical immutable payload storage from coordinator
//! plaintext hashing, encoding, and metadata orchestration. [`LocalPayloadAdapter`]
//! implements [`PayloadTransport`] over Phase 2's [`LocalPayloadStore`] on Tokio's
//! blocking pool gated by a [`Semaphore`] and tracked by [`OperationTracker`].

use std::future::Future;
use std::io::Cursor;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use meshdrive_core::{ByteCount, ChunkGenerationId, PayloadDigest};
use meshdrive_storage::{LocalPayloadStore, PayloadMetadata, PutOutcome};
use tokio::sync::Semaphore;

use crate::error::CoordinatorError;
use crate::lock::OperationTracker;

/// Boxed future type returned by [`PayloadTransport`] operations.
pub type TransportFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, CoordinatorError>> + Send + 'a>>;

/// Transport-independent physical payload storage boundary.
///
/// Implementations store and retrieve opaque, already-encoded payload bytes
/// addressed by [`ChunkGenerationId`] without performing plaintext hashing,
/// development-envelope encoding, or encryption.
pub trait PayloadTransport: Send + Sync + std::fmt::Debug {
    /// Ensure this upload has independent evidence on enough nodes.
    fn ensure_replicas(
        &self,
        _upload: meshdrive_core::UploadId,
        _rf: u16,
        _id: ChunkGenerationId,
        _data: Bytes,
    ) -> TransportFuture<'_, ()> {
        Box::pin(async {
            Err(CoordinatorError::InvalidInput(
                "replication requires remote transport".into(),
            ))
        })
    }
    /// Check every owner during explicit verification.
    fn scrub<'a>(
        &'a self,
        id: ChunkGenerationId,
        len: ByteCount,
        digest: PayloadDigest,
        _checks: &'a mut meshdrive_protocol::api::ReplicaChecks,
    ) -> TransportFuture<'a, Bytes> {
        self.get_verified_payload(id, len, digest)
    }
    /// Persists an opaque immutable payload for `gen_id` and verifies its length and digest.
    fn put_immutable_payload(
        &self,
        gen_id: ChunkGenerationId,
        payload_len: ByteCount,
        payload_digest: PayloadDigest,
        payload_bytes: Bytes,
    ) -> TransportFuture<'_, PutOutcome>;

    /// Retrieves an opaque payload for `gen_id` after verifying its length and `PayloadDigest`.
    fn get_verified_payload(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> TransportFuture<'_, Bytes>;

    /// Verifies persisted payload length and `PayloadDigest` without returning payload bytes.
    fn verify_payload(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> TransportFuture<'_, ()>;

    /// Inspects physical payload metadata.
    fn inspect_payload(&self, gen_id: ChunkGenerationId) -> TransportFuture<'_, PayloadMetadata>;
}

/// Coordinator adapter over [`LocalPayloadStore`] with bounded blocking concurrency.
#[derive(Debug, Clone)]
pub struct LocalPayloadAdapter {
    store: Arc<LocalPayloadStore>,
    blocking_permits: Arc<Semaphore>,
    tracker: Arc<OperationTracker>,
}

impl LocalPayloadAdapter {
    /// Wraps `store` with a `max_blocking_tasks` concurrency bound and lifecycle tracker.
    #[must_use]
    pub fn new(
        store: LocalPayloadStore,
        max_blocking_tasks: usize,
        tracker: Arc<OperationTracker>,
    ) -> Self {
        Self {
            store: Arc::new(store),
            blocking_permits: Arc::new(Semaphore::new(max_blocking_tasks.max(1))),
            tracker,
        }
    }
}

impl PayloadTransport for LocalPayloadAdapter {
    fn put_immutable_payload(
        &self,
        gen_id: ChunkGenerationId,
        payload_len: ByteCount,
        payload_digest: PayloadDigest,
        payload_bytes: Bytes,
    ) -> TransportFuture<'_, PutOutcome> {
        Box::pin(async move {
            let permit = self
                .blocking_permits
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| {
                    CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
                })?;
            let store = Arc::clone(&self.store);
            let op_guard = self.tracker.enter();

            tokio::task::spawn_blocking(move || {
                let _op_guard = op_guard;
                let _permit = permit;
                let outcome = store.put_immutable(
                    gen_id,
                    payload_len,
                    payload_digest,
                    Cursor::new(payload_bytes.as_ref()),
                )?;
                Ok(outcome)
            })
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "blocking storage task panicked");
                CoordinatorError::Internal("storage task failed".to_owned())
            })?
        })
    }

    fn get_verified_payload(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> TransportFuture<'_, Bytes> {
        Box::pin(async move {
            let permit = self
                .blocking_permits
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| {
                    CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
                })?;
            let store = Arc::clone(&self.store);
            let op_guard = self.tracker.enter();

            tokio::task::spawn_blocking(move || {
                let _op_guard = op_guard;
                let _permit = permit;
                let raw = store.get_verified(gen_id, expected_len, expected_digest)?;
                Ok(Bytes::from(raw))
            })
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "blocking read task panicked");
                CoordinatorError::Internal("storage read task failed".to_owned())
            })?
        })
    }

    fn verify_payload(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> TransportFuture<'_, ()> {
        Box::pin(async move {
            let permit = self
                .blocking_permits
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| {
                    CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
                })?;
            let store = Arc::clone(&self.store);
            let op_guard = self.tracker.enter();

            tokio::task::spawn_blocking(move || {
                let _op_guard = op_guard;
                let _permit = permit;
                store.verify(gen_id, expected_len, expected_digest)?;
                Ok(())
            })
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "blocking verify task panicked");
                CoordinatorError::Internal("storage verify task failed".to_owned())
            })?
        })
    }

    fn inspect_payload(&self, gen_id: ChunkGenerationId) -> TransportFuture<'_, PayloadMetadata> {
        Box::pin(async move {
            let permit = self
                .blocking_permits
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| {
                    CoordinatorError::ServiceUnavailable("storage shutting down".to_owned())
                })?;
            let store = Arc::clone(&self.store);
            let op_guard = self.tracker.enter();

            tokio::task::spawn_blocking(move || {
                let _op_guard = op_guard;
                let _permit = permit;
                Ok(store.inspect(gen_id)?)
            })
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "blocking inspect task panicked");
                CoordinatorError::Internal("storage inspect task failed".to_owned())
            })?
        })
    }
}
