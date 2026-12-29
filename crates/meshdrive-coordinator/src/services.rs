//! Coordinator application services: validation, persistent deduplication,
//! streaming upload ingestion, verified download streaming, and file verification.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use meshdrive_core::{
    ByteCount, ChunkGenerationId, ChunkId, ChunkSize, FileId, FileManifestBuilder,
    IncrementalPlaintextHasher, PlaintextDigest, UploadId, hash_payload, hash_plaintext_chunk,
};
use meshdrive_protocol::{
    FileInspectResponse, FileListResponse, FileMetadata, TransferListResponse, UploadStatus,
    VerificationStatus, VerifyFileResponse,
};
use meshdrive_storage::{decode_dev_payload, encode_dev_payload};
use tokio::sync::{Notify, Semaphore};

use crate::cluster::RemoteNodeClient;
use crate::config::{CoordinatorConfig, StorageMode};
use crate::error::CoordinatorError;
use crate::lock::LifecycleController;
use crate::metadata::{ChunkResolution, IdempotencyLookup, MetadataRepository};
use crate::storage::PayloadTransport;

/// Maximum manifest entries returned by default in `GET /api/v1/files/{id}`.
pub const DEFAULT_INSPECT_MANIFEST_LIMIT: u32 = 1_000;
/// Maximum page size for list endpoints.
pub const MAX_PAGE_LIMIT: u32 = 200;

/// Test-only fault-injection boundaries for Phase 3 crash-consistency verification.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoordinatorFaultPoint {
    BeforeUploadCreate,
    AfterUploadCreate,
    AfterClaimPersist,
    BeforePayloadPublish,
    AfterPayloadPublish,
    BeforeGenActivate,
    AfterGenActivate,
    BeforeManifestStage,
    AfterManifestStage,
    BeforeFinalCommit,
    AfterFinalCommit,
}

type FaultHook = Arc<dyn Fn(CoordinatorFaultPoint) -> Result<(), CoordinatorError> + Send + Sync>;

/// Validates a logical filename against flat-namespace safety rules.
pub fn validate_filename(name: &str) -> Result<String, CoordinatorError> {
    if name.is_empty() {
        return Err(CoordinatorError::InvalidInput(
            "filename cannot be empty".to_owned(),
        ));
    }
    if name.len() > 255 {
        return Err(CoordinatorError::InvalidInput(
            "filename exceeds 255 UTF-8 bytes".to_owned(),
        ));
    }
    if name == "." || name == ".." {
        return Err(CoordinatorError::InvalidInput(
            "filename cannot be '.' or '..'".to_owned(),
        ));
    }
    if name
        .bytes()
        .any(|b| b == 0 || b == b'/' || b == b'\\' || b < 0x20 || b == 0x7f)
    {
        return Err(CoordinatorError::InvalidInput(
            "filename contains forbidden path separator or control character".to_owned(),
        ));
    }
    Ok(name.to_owned())
}

/// Computes a canonical idempotency request fingerprint.
#[must_use]
pub fn compute_request_fingerprint(
    file_name: &str,
    expected_size: Option<ByteCount>,
    expected_digest: Option<PlaintextDigest>,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"meshdrive-upload-v1\0");
    hasher.update(&(file_name.len() as u64).to_le_bytes());
    hasher.update(file_name.as_bytes());
    match expected_size {
        Some(s) => {
            hasher.update(&[1]);
            hasher.update(&s.as_u64().to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    match expected_digest {
        Some(d) => {
            hasher.update(&[1]);
            hasher.update(d.as_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.finalize().to_hex().to_string()
}

/// Core coordinator application services.
#[derive(Clone)]
pub struct CoordinatorServices {
    pub(crate) cipher: Option<Arc<crate::crypto::Cipher>>,
    pub(crate) repo: MetadataRepository,
    storage: Arc<dyn PayloadTransport>,
    pub(crate) tracker: Arc<LifecycleController>,
    remote_client: RemoteNodeClient,
    storage_mode: StorageMode,
    default_rf: u16,
    credentials: std::path::PathBuf,
    enrollment: Arc<Semaphore>,
    allow_docker_node_endpoints: bool,
    health_failure_threshold: u32,
    health_stale_after_secs: u64,
    chunk_size: ChunkSize,
    max_upload_bytes: ByteCount,
    claim_lease_secs: i64,
    upload_idle_timeout: Duration,
    upload_permits: Arc<Semaphore>,
    download_permits: Arc<Semaphore>,
    claim_waiters: Arc<Mutex<HashMap<PlaintextDigest, Weak<Notify>>>>,
    fault_hook: Option<FaultHook>,
}

impl std::fmt::Debug for CoordinatorServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoordinatorServices")
            .field("chunk_size", &self.chunk_size)
            .field("max_upload_bytes", &self.max_upload_bytes)
            .finish_non_exhaustive()
    }
}

impl CoordinatorServices {
    /// Constructs coordinator application services.
    pub(crate) fn new(
        cipher: Option<Arc<crate::crypto::Cipher>>,
        repo: MetadataRepository,
        storage: Arc<dyn PayloadTransport>,
        tracker: Arc<LifecycleController>,
        chunk_size: ChunkSize,
        config: &CoordinatorConfig,
    ) -> Result<Self, CoordinatorError> {
        let max_payload_bytes = chunk_size.as_byte_count().as_u64().saturating_add(4096);
        let remote_client = RemoteNodeClient::configured(
            config.node_ca_file.as_deref(),
            &config.lan_node_endpoints,
            Duration::from_secs(config.remote_request_timeout_secs),
            max_payload_bytes,
        )?;
        Ok(Self {
            cipher,
            enrollment: Arc::new(Semaphore::new(1)),
            credentials: config.state_dir.join("credentials"),
            repo,
            storage,
            tracker,
            remote_client,
            storage_mode: config.storage_mode,
            default_rf: config.default_replication_factor.map_or(
                if config.storage_mode == StorageMode::RemoteCluster {
                    2
                } else {
                    1
                },
                |v| v.get(),
            ),
            allow_docker_node_endpoints: config.allow_docker_node_endpoints,
            health_failure_threshold: config.health_failure_threshold,
            health_stale_after_secs: config.health_stale_after_secs,
            chunk_size,
            max_upload_bytes: ByteCount::new(config.max_upload_bytes),
            claim_lease_secs: config.claim_lease_secs,
            upload_idle_timeout: Duration::from_secs(config.upload_idle_timeout_secs),
            upload_permits: Arc::new(Semaphore::new(config.max_concurrent_uploads)),
            download_permits: Arc::new(Semaphore::new(config.max_concurrent_downloads)),
            claim_waiters: Arc::new(Mutex::new(HashMap::new())),
            fault_hook: None,
        })
    }

    /// Installs a test-only fault-injection hook.
    #[doc(hidden)]
    #[must_use]
    pub fn with_fault_hook(mut self, hook: FaultHook) -> Self {
        self.fault_hook = Some(hook);
        self
    }

    fn check_fault(&self, point: CoordinatorFaultPoint) -> Result<(), CoordinatorError> {
        if let Some(hook) = &self.fault_hook {
            hook(point)?;
        }
        Ok(())
    }

    /// Returns the configured fixed [`ChunkSize`].
    #[must_use]
    pub const fn chunk_size(&self) -> ChunkSize {
        self.chunk_size
    }

    /// Streams an upload body into persistent deduplicated chunks and commits the file atomically.
    pub async fn ingest_upload<S, E>(
        &self,
        raw_file_name: &str,
        idempotency_key: Option<&str>,
        expected_size: Option<ByteCount>,
        expected_digest: Option<PlaintextDigest>,
        body_stream: S,
    ) -> Result<(FileMetadata, bool), CoordinatorError>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: std::fmt::Display,
    {
        self.ingest_with_rf(
            None,
            raw_file_name,
            idempotency_key,
            expected_size,
            expected_digest,
            body_stream,
        )
        .await
    }

    /// Effective default for new uploads.
    pub const fn default_rf(&self) -> u16 {
        self.default_rf
    }

    /// Upload with an optional per-file replication requirement.
    pub async fn ingest_with_rf<S, E>(
        &self,
        requested: Option<u16>,
        raw_file_name: &str,
        idempotency_key: Option<&str>,
        expected_size: Option<ByteCount>,
        expected_digest: Option<PlaintextDigest>,
        mut body_stream: S,
    ) -> Result<(FileMetadata, bool), CoordinatorError>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: std::fmt::Display,
    {
        let rf =
            meshdrive_core::ReplicationFactor::new(requested.unwrap_or(self.default_rf))?.get();
        if self.storage_mode == StorageMode::LocalDevelopment && rf != 1 {
            return Err(CoordinatorError::InvalidInput(
                "local storage requires RF1".into(),
            ));
        }
        let file_name = validate_filename(raw_file_name)?;
        if let Some(exp) = expected_size
            && exp > self.max_upload_bytes
        {
            return Err(CoordinatorError::PayloadTooLarge(format!(
                "expected size {} exceeds maximum upload limit {}",
                exp.as_u64(),
                self.max_upload_bytes.as_u64()
            )));
        }

        let _op_guard = self.tracker.try_enter()?;
        let _permit = self
            .upload_permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                CoordinatorError::ServiceUnavailable(
                    "maximum concurrent uploads reached; retry shortly".to_owned(),
                )
            })?;

        self.check_fault(CoordinatorFaultPoint::BeforeUploadCreate)?;

        let fingerprint = idempotency_key.map(|_| {
            let fp = compute_request_fingerprint(&file_name, expected_size, expected_digest);
            if rf == 1 { fp } else { format!("{fp}:rf{rf}") }
        });

        // SQLite can finish COMMIT after the awaiting task is cancelled. Arm
        // cleanup for our fresh ID before yielding to the database driver.
        let upload_id = UploadId::new();
        let mut cleanup_guard = UploadCleanupGuard {
            upload_id,
            repo: self.repo.clone(),
            tracker: Arc::clone(&self.tracker),
            finished: false,
        };

        let lookup = self
            .repo
            .begin_upload(
                upload_id,
                rf,
                &file_name,
                expected_size,
                idempotency_key,
                fingerprint.as_deref(),
            )
            .await;
        cleanup_guard.finished = !matches!(lookup, Ok(IdempotencyLookup::StartedNew(_)));
        match lookup? {
            IdempotencyLookup::AlreadyCommitted(meta) => return Ok((meta, false)),
            IdempotencyLookup::InProgress(id) => {
                return Err(CoordinatorError::IdempotencyConflict(format!(
                    "upload {id} with this Idempotency-Key is currently in progress"
                )));
            }
            IdempotencyLookup::StartedNew(_) => {}
        };

        self.check_fault(CoordinatorFaultPoint::AfterUploadCreate)?;

        let result = self
            .process_upload_stream(
                upload_id,
                rf,
                &file_name,
                expected_size,
                expected_digest,
                &mut body_stream,
            )
            .await;

        match result {
            Ok(meta) => {
                cleanup_guard.finished = true;
                Ok((meta, true))
            }
            Err(err) => {
                let (code, msg) = match &err {
                    CoordinatorError::InvalidInput(m) => ("INVALID_INPUT", m.as_str()),
                    CoordinatorError::PayloadTooLarge(m) => ("PAYLOAD_TOO_LARGE", m.as_str()),
                    CoordinatorError::RequestTimeout(m) => ("REQUEST_TIMEOUT", m.as_str()),
                    CoordinatorError::Conflict(m) => ("CONFLICT", m.as_str()),
                    CoordinatorError::IntegrityFailure(m) => {
                        ("CHUNK_INTEGRITY_FAILURE", m.as_str())
                    }
                    _ => ("UPLOAD_FAILED", "upload failed before commit"),
                };
                if let Err(cleanup_err) = self
                    .repo
                    .mark_upload_terminal_failure(upload_id, "FAILED", code, msg)
                    .await
                {
                    tracing::error!(
                        error = %cleanup_err,
                        upload_id = %upload_id,
                        "failed to mark failed upload terminal state"
                    );
                } else {
                    cleanup_guard.finished = true;
                }
                Err(err)
            }
        }
    }

    async fn process_upload_stream<S, E>(
        &self,
        upload_id: UploadId,
        rf: u16,
        file_name: &str,
        expected_size: Option<ByteCount>,
        expected_digest: Option<PlaintextDigest>,
        body_stream: &mut S,
    ) -> Result<FileMetadata, CoordinatorError>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
        E: std::fmt::Display,
    {
        let file_id = FileId::new();
        let mut manifest_builder = FileManifestBuilder::new(file_id, self.chunk_size);
        let mut file_hasher = IncrementalPlaintextHasher::new();
        let chunk_cap = self.chunk_size.as_usize();
        let mut buf = Vec::with_capacity(chunk_cap);
        let mut total_received = ByteCount::ZERO;
        let mut chunk_index: u64 = 0;
        let mut next_offset = ByteCount::ZERO;
        let mut idle_deadline = tokio::time::Instant::now() + self.upload_idle_timeout;

        loop {
            let frame_opt = tokio::select! {
                res = body_stream.next() => res,
                () = tokio::time::sleep_until(idle_deadline) => {
                    return Err(CoordinatorError::RequestTimeout(
                        "upload stalled: no body data received before idle timeout".to_owned(),
                    ));
                }
            };

            let Some(frame_res) = frame_opt else {
                break;
            };
            let frame = frame_res
                .map_err(|_| CoordinatorError::InvalidInput("request stream error".into()))?;
            if frame.is_empty() {
                // Empty frames do not constitute meaningful progress and must not reset the idle timer.
                continue;
            }
            idle_deadline = tokio::time::Instant::now() + self.upload_idle_timeout;

            let mut slice = frame.as_ref();
            while !slice.is_empty() {
                let need = chunk_cap - buf.len();
                let take = need.min(slice.len());
                total_received = total_received.checked_add(ByteCount::new(take as u64))?;

                if total_received > self.max_upload_bytes {
                    return Err(CoordinatorError::PayloadTooLarge(format!(
                        "upload exceeded maximum allowed {} bytes",
                        self.max_upload_bytes.as_u64()
                    )));
                }
                if let Some(exp) = expected_size
                    && total_received > exp
                {
                    return Err(CoordinatorError::InvalidInput(
                        "upload body exceeded declared X-Expected-Size".to_owned(),
                    ));
                }

                buf.extend_from_slice(&slice[..take]);
                slice = &slice[take..];

                if buf.len() == chunk_cap {
                    let chunk_bytes = std::mem::replace(&mut buf, Vec::with_capacity(chunk_cap));
                    file_hasher.update(&chunk_bytes);
                    let len = ByteCount::new(chunk_bytes.len() as u64);
                    let (chunk_id, gen_id, p_digest) = self
                        .persist_or_dedup_chunk(upload_id, rf, chunk_bytes)
                        .await?;

                    self.check_fault(CoordinatorFaultPoint::BeforeManifestStage)?;
                    manifest_builder.push_chunk(len, p_digest, chunk_id, gen_id)?;
                    self.repo
                        .stage_upload_chunk(
                            upload_id,
                            chunk_index,
                            chunk_id,
                            gen_id,
                            next_offset,
                            len,
                        )
                        .await?;
                    self.check_fault(CoordinatorFaultPoint::AfterManifestStage)?;

                    next_offset = next_offset.checked_add(len)?;
                    chunk_index = chunk_index.checked_add(1).ok_or_else(|| {
                        CoordinatorError::Internal("chunk index overflow".to_owned())
                    })?;
                    self.repo
                        .update_upload_progress(upload_id, next_offset)
                        .await?;
                    // Exclude storage processing time from client body idle timeout.
                    idle_deadline = tokio::time::Instant::now() + self.upload_idle_timeout;
                }
            }
        }

        if !buf.is_empty() {
            file_hasher.update(&buf);
            let len = ByteCount::new(buf.len() as u64);
            let (chunk_id, gen_id, p_digest) =
                self.persist_or_dedup_chunk(upload_id, rf, buf).await?;

            self.check_fault(CoordinatorFaultPoint::BeforeManifestStage)?;
            manifest_builder.push_chunk(len, p_digest, chunk_id, gen_id)?;
            self.repo
                .stage_upload_chunk(upload_id, chunk_index, chunk_id, gen_id, next_offset, len)
                .await?;
            self.check_fault(CoordinatorFaultPoint::AfterManifestStage)?;

            next_offset = next_offset.checked_add(len)?;
            self.repo
                .update_upload_progress(upload_id, next_offset)
                .await?;
        }

        if let Some(exp) = expected_size
            && total_received != exp
        {
            return Err(CoordinatorError::InvalidInput(format!(
                "upload size {} did not match declared X-Expected-Size {}",
                total_received.as_u64(),
                exp.as_u64()
            )));
        }

        let file_digest = file_hasher.finalize();
        if let Some(exp_digest) = expected_digest
            && file_digest != exp_digest
        {
            return Err(CoordinatorError::InvalidInput(
                "uploaded content digest did not match X-Expected-Digest".to_owned(),
            ));
        }

        let manifest = manifest_builder.build(file_digest)?;
        self.check_fault(CoordinatorFaultPoint::BeforeFinalCommit)?;
        let meta = self
            .repo
            .commit_upload_to_file(
                upload_id,
                manifest.file_id(),
                file_name,
                manifest.total_size(),
                manifest.file_plaintext_digest(),
                manifest.chunk_size(),
            )
            .await?;
        self.check_fault(CoordinatorFaultPoint::AfterFinalCommit)?;
        Ok(meta)
    }

    async fn persist_or_dedup_chunk(
        &self,
        upload_id: UploadId,
        rf: u16,
        plaintext: Vec<u8>,
    ) -> Result<(ChunkId, ChunkGenerationId, PlaintextDigest), CoordinatorError> {
        let plaintext_digest = hash_plaintext_chunk(&plaintext);
        let plaintext_len = ByteCount::new(plaintext.len() as u64);
        let deadline = tokio::time::Instant::now()
            + Duration::from_secs(u64::try_from(self.claim_lease_secs.max(1)).unwrap_or(60));

        loop {
            let notify = self.get_or_insert_waiter(plaintext_digest);
            // Register listener BEFORE checking SQLite to prevent missed wakeups.
            let notified = notify.notified();

            match self
                .repo
                .claim_or_resolve_chunk(
                    upload_id,
                    plaintext_digest,
                    plaintext_len,
                    self.claim_lease_secs,
                )
                .await?
            {
                ChunkResolution::Active {
                    chunk_id,
                    generation_id,
                    payload_digest,
                    payload_length,
                    ..
                } => {
                    if self.storage_mode == StorageMode::RemoteCluster {
                        let encoded = if let Some(cipher) = &self.cipher {
                            // Reuse the authenticated original nonce, ciphertext and tag.
                            let bytes = self
                                .storage
                                .get_verified_payload(generation_id, payload_length, payload_digest)
                                .await?;
                            let original = cipher.open(
                                crate::crypto::Context {
                                    chunk: chunk_id,
                                    generation: generation_id,
                                    digest: plaintext_digest,
                                    len: plaintext_len.as_u64(),
                                },
                                &bytes,
                            )?;
                            if original.as_slice() != plaintext {
                                return Err(CoordinatorError::IntegrityFailure(
                                    "canonical plaintext mismatch".into(),
                                ));
                            }
                            bytes
                        } else {
                            Bytes::from(encode_dev_payload(&plaintext))
                        };
                        if encoded.len() as u64 != payload_length.as_u64()
                            || hash_payload(&encoded) != payload_digest
                        {
                            return Err(CoordinatorError::IntegrityFailure(
                                "canonical descriptor mismatch".into(),
                            ));
                        }
                        self.storage
                            .ensure_replicas(upload_id, rf, generation_id, encoded)
                            .await?;
                    } else {
                        self.storage
                            .verify_payload(generation_id, payload_length, payload_digest)
                            .await?;
                    }
                    return Ok((chunk_id, generation_id, plaintext_digest));
                }
                ChunkResolution::ClaimedBySelf {
                    chunk_id,
                    generation_id,
                    claim_attempt_id,
                } => {
                    let claim_guard = ClaimWaiterGuard {
                        services: self,
                        digest: plaintext_digest,
                        disarmed: false,
                    };
                    self.check_fault(CoordinatorFaultPoint::AfterClaimPersist)?;
                    self.check_fault(CoordinatorFaultPoint::BeforePayloadPublish)?;

                    let encoded = match &self.cipher {
                        Some(cipher) => cipher.seal(
                            crate::crypto::Context {
                                chunk: chunk_id,
                                generation: generation_id,
                                digest: plaintext_digest,
                                len: plaintext_len.as_u64(),
                            },
                            &plaintext,
                        )?,
                        None => encode_dev_payload(&plaintext),
                    };
                    let payload_len = ByteCount::new(encoded.len() as u64);
                    let payload_digest = hash_payload(&encoded);

                    if self.storage_mode == StorageMode::RemoteCluster {
                        self.storage
                            .ensure_replicas(upload_id, rf, generation_id, Bytes::from(encoded))
                            .await?;
                    } else {
                        self.storage
                            .put_immutable_payload(
                                generation_id,
                                payload_len,
                                payload_digest,
                                Bytes::from(encoded),
                            )
                            .await?;
                    }
                    self.check_fault(CoordinatorFaultPoint::AfterPayloadPublish)?;

                    self.check_fault(CoordinatorFaultPoint::BeforeGenActivate)?;
                    let activated = self
                        .repo
                        .activate_claimed_generation(
                            chunk_id,
                            generation_id,
                            claim_attempt_id,
                            payload_digest,
                            payload_len,
                        )
                        .await?;
                    drop(claim_guard);
                    if !activated {
                        return Err(CoordinatorError::Conflict(
                            "chunk creation claim was superseded before activation".to_owned(),
                        ));
                    }
                    self.check_fault(CoordinatorFaultPoint::AfterGenActivate)?;
                    return Ok((chunk_id, generation_id, plaintext_digest));
                }
                ChunkResolution::ClaimedByOther => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(CoordinatorError::ServiceUnavailable(
                            "timed out waiting for concurrent chunk creation".to_owned(),
                        ));
                    }
                    tokio::select! {
                        () = notified => {}
                        () = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                }
            }
        }
    }

    fn get_or_insert_waiter(&self, digest: PlaintextDigest) -> Arc<Notify> {
        let mut guard = self
            .claim_waiters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.retain(|_, weak| weak.strong_count() > 0);
        if let Some(existing) = guard.get(&digest).and_then(Weak::upgrade) {
            return existing;
        }
        let notify = Arc::new(Notify::new());
        guard.insert(digest, Arc::downgrade(&notify));
        notify
    }

    fn notify_and_remove_waiter(&self, digest: PlaintextDigest) {
        let waiter = {
            let mut guard = self
                .claim_waiters
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.remove(&digest).and_then(|weak| weak.upgrade())
        };
        if let Some(w) = waiter {
            w.notify_waiters();
        }
    }

    /// Lists committed files with bounded pagination.
    pub async fn list_files(
        &self,
        limit: Option<u32>,
        offset: Option<u32>,
        search: Option<&str>,
    ) -> Result<FileListResponse, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        let limit = validate_page_limit(limit)?;
        let offset = offset.unwrap_or(0);
        self.repo.list_files(limit, offset, search).await
    }

    /// Inspects a file's metadata and bounded manifest.
    pub async fn inspect_file(
        &self,
        file_id: FileId,
    ) -> Result<FileInspectResponse, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        self.repo
            .inspect_file(file_id, DEFAULT_INSPECT_MANIFEST_LIMIT)
            .await
    }

    /// Renames a committed file's logical metadata.
    pub async fn rename_file(
        &self,
        file_id: FileId,
        new_name: &str,
    ) -> Result<FileMetadata, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        let validated = validate_filename(new_name)?;
        self.repo.rename_file(file_id, &validated).await
    }

    /// Logically deletes a file without physically removing shared chunks.
    pub async fn delete_file(&self, file_id: FileId) -> Result<FileMetadata, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        self.repo.soft_delete_file(file_id).await
    }

    /// Inspects one upload operation.
    pub async fn get_upload(&self, upload_id: UploadId) -> Result<UploadStatus, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        self.repo.get_upload_status(upload_id).await
    }

    /// Lists upload operations with bounded pagination.
    pub async fn list_uploads(
        &self,
        limit: Option<u32>,
        offset: Option<u32>,
    ) -> Result<TransferListResponse, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        let limit = validate_page_limit(limit)?;
        let offset = offset.unwrap_or(0);
        self.repo.list_uploads(limit, offset).await
    }

    /// Verifies every chunk and the whole-file digest of a committed file.
    pub async fn verify_file(
        &self,
        file_id: FileId,
    ) -> Result<VerifyFileResponse, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        let mut checks = meshdrive_protocol::api::ReplicaChecks::default();
        let _permit = self
            .download_permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| CoordinatorError::ServiceUnavailable("verification busy".into()))?;
        let (file, chunks) = match self.repo.get_committed_file_chunks(file_id).await {
            Ok(res) => res,
            Err(CoordinatorError::IntegrityFailure(msg)) => {
                return Ok(VerifyFileResponse {
                    replicas: checks,
                    file_id,
                    status: VerificationStatus::Inconsistent,
                    verified_chunks: 0,
                    total_chunks: 0,
                    message: msg,
                });
            }
            Err(e) => return Err(e),
        };

        checks.required = file.effective_replication_factor;
        let total_chunks = chunks.len() as u64;
        let mut verified_chunks: u64 = 0;
        let mut file_hasher = IncrementalPlaintextHasher::new();

        for chunk in chunks {
            let raw_res = self
                .storage
                .scrub(
                    chunk.generation_id,
                    chunk.payload_length,
                    chunk.payload_digest,
                    &mut checks,
                )
                .await;
            let raw = match raw_res {
                Ok(bytes) => bytes,
                Err(CoordinatorError::IntegrityFailure(_)) => {
                    if self.storage_mode == StorageMode::RemoteCluster {
                        continue;
                    }
                    let status = if self.storage_mode == StorageMode::LocalDevelopment {
                        match self.storage.inspect_payload(chunk.generation_id).await {
                            Err(CoordinatorError::IntegrityFailure(_)) => {
                                VerificationStatus::Missing
                            }
                            _ => VerificationStatus::Corrupted,
                        }
                    } else {
                        VerificationStatus::Corrupted
                    };
                    return Ok(VerifyFileResponse {
                        replicas: checks,
                        file_id,
                        status,
                        verified_chunks,
                        total_chunks,
                        message: format!("chunk {} failed verification", chunk.chunk_index),
                    });
                }
                Err(e) => return Err(e),
            };

            let decoded = match decode(self.cipher.as_deref(), &chunk, &raw) {
                Ok(pt) => pt,
                Err(_) => {
                    return Ok(VerifyFileResponse {
                        replicas: checks,
                        file_id,
                        status: VerificationStatus::Corrupted,
                        verified_chunks,
                        total_chunks,
                        message: format!("chunk {} payload envelope invalid", chunk.chunk_index),
                    });
                }
            };

            let plaintext = decoded.as_slice();
            if ByteCount::new(plaintext.len() as u64) != chunk.plaintext_length
                || hash_plaintext_chunk(plaintext) != chunk.plaintext_digest
            {
                return Ok(VerifyFileResponse {
                    replicas: checks,
                    file_id,
                    status: VerificationStatus::Corrupted,
                    verified_chunks,
                    total_chunks,
                    message: format!("chunk {} plaintext integrity mismatch", chunk.chunk_index),
                });
            }

            file_hasher.update(plaintext);
            verified_chunks += 1;
        }

        if verified_chunks != total_chunks {
            let status = if checks.unknown + checks.unreachable > 0 {
                VerificationStatus::Unavailable
            } else if checks.corrupt + checks.authentication_failed > 0 {
                VerificationStatus::Corrupted
            } else {
                VerificationStatus::Missing
            };
            return Ok(VerifyFileResponse {
                replicas: checks,
                file_id,
                status,
                verified_chunks,
                total_chunks,
                message: "all recorded replicas exhausted for one or more chunks".into(),
            });
        }
        if file_hasher.finalize() != file.file_plaintext_digest {
            return Ok(VerifyFileResponse {
                replicas: checks,
                file_id,
                status: VerificationStatus::Corrupted,
                verified_chunks,
                total_chunks,
                message: "whole-file digest mismatch".to_owned(),
            });
        }

        Ok(VerifyFileResponse {
            replicas: checks,
            file_id,
            status: VerificationStatus::Valid,
            verified_chunks,
            total_chunks,
            message: "all chunks and whole-file digest verified".to_owned(),
        })
    }

    /// Resolves a committed file and returns a verified, ordered byte stream.
    pub async fn stream_download(
        &self,
        file_id: FileId,
    ) -> Result<
        (
            FileMetadata,
            Pin<Box<dyn Stream<Item = Result<Bytes, CoordinatorError>> + Send>>,
        ),
        CoordinatorError,
    > {
        let op_guard = self.tracker.try_enter()?;
        let permit = self
            .download_permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                CoordinatorError::ServiceUnavailable(
                    "maximum concurrent downloads reached; retry shortly".to_owned(),
                )
            })?;

        let (file, chunks) = self.repo.get_committed_file_chunks(file_id).await?;
        let storage = Arc::clone(&self.storage);
        let expected_size = file.size_bytes;
        let expected_digest = file.file_plaintext_digest;
        if chunks.is_empty() && expected_digest != hash_plaintext_chunk(&[]) {
            return Err(CoordinatorError::IntegrityFailure(
                "empty file digest mismatch".into(),
            ));
        }

        let cipher = self.cipher.clone();
        let stream = futures_util::stream::try_unfold(
            (
                chunks.into_iter(),
                storage,
                IncrementalPlaintextHasher::new(),
                ByteCount::ZERO,
                Some((permit, op_guard)),
                false,
            ),
            move |(mut iter, storage, mut hasher, mut sent, guards, done)| {
                let cipher = cipher.clone();
                async move {
                    if done {
                        drop(guards);
                        return Ok(None);
                    }

                    if let Some(chunk) = iter.next() {
                        let raw = storage
                            .get_verified_payload(
                                chunk.generation_id,
                                chunk.payload_length,
                                chunk.payload_digest,
                            )
                            .await?;
                        let decoded = decode(cipher.as_deref(), &chunk, &raw)?;
                        let plaintext = decoded.as_slice();
                        if ByteCount::new(plaintext.len() as u64) != chunk.plaintext_length
                            || hash_plaintext_chunk(plaintext) != chunk.plaintext_digest
                        {
                            return Err(CoordinatorError::IntegrityFailure(
                                "chunk plaintext verification failed during download".to_owned(),
                            ));
                        }

                        hasher.update(plaintext);
                        sent = sent.checked_add(chunk.plaintext_length)?;
                        // A Content-Length consumer need not poll again after the
                        // last frame. Withhold it until the whole file is verified.
                        let last = iter.len() == 0;
                        if last
                            && (sent != expected_size
                                || std::mem::take(&mut hasher).finalize() != expected_digest)
                        {
                            return Err(CoordinatorError::IntegrityFailure(
                                "reconstructed file size or digest mismatch".into(),
                            ));
                        }
                        let bytes = Bytes::copy_from_slice(plaintext);
                        Ok(Some((bytes, (iter, storage, hasher, sent, guards, last))))
                    } else {
                        drop(guards);
                        Ok(None)
                    }
                }
            },
        );

        Ok((file, Box::pin(stream)))
    }

    fn check_freshness(
        &self,
        cap: &meshdrive_protocol::NodeCapacityResponse,
    ) -> Result<(), CoordinatorError> {
        let observed = chrono::DateTime::parse_from_rfc3339(&cap.observed_at)
            .map_err(|_| CoordinatorError::IntegrityFailure("invalid capacity timestamp".into()))?;
        let age = chrono::Utc::now().signed_duration_since(observed);
        if age > chrono::Duration::seconds(i64::try_from(self.health_stale_after_secs).unwrap_or(0))
            || age < chrono::Duration::seconds(-1)
        {
            return Err(CoordinatorError::ServiceUnavailable(
                "stale or future capacity timestamp".into(),
            ));
        }
        Ok(())
    }

    /// Enrolls a new storage node after validating its endpoint, credential, identity, and protocol.
    pub async fn enroll_node(
        &self,
        req: meshdrive_protocol::EnrollNodeRequest,
    ) -> Result<meshdrive_protocol::NodeSummary, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        if req.failure_domain.as_ref().is_some_and(|d| {
            d.is_empty()
                || d.len() > 64
                || !d
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        }) {
            return Err(CoordinatorError::InvalidInput(
                "invalid failure domain".into(),
            ));
        }
        let display_name = req.display_name.trim();
        if display_name.is_empty() || display_name.len() > 128 {
            return Err(CoordinatorError::InvalidInput(
                "display_name must be between 1 and 128 characters".to_owned(),
            ));
        }
        let endpoint = self
            .remote_client
            .endpoint(&req.endpoint_url, self.allow_docker_node_endpoints)?;
        let allowed = self.credentials.join(req.expected_node_id.to_string());
        if std::path::Path::new(&req.outbound_credential_ref) != allowed {
            return Err(CoordinatorError::InvalidInput(
                "credential must match state_dir/credentials/<node-id>".into(),
            ));
        }
        // Reject duplicate IDs before sending a registered credential anywhere.
        // Keep this guard across network I/O, but never hold a database transaction.
        let _enrollment = self.enrollment.try_acquire().map_err(|_| {
            CoordinatorError::ServiceUnavailable("another enrollment is in progress".into())
        })?;
        self.repo
            .ensure_unregistered(req.expected_node_id, &endpoint)
            .await?;
        let token = crate::cluster::read_credential(
            req.outbound_credential_ref.clone(),
            self.cipher.is_some(),
        )
        .await?;

        let ident = self.remote_client.get_identity(&endpoint, &token).await?;
        if ident.node_id != req.expected_node_id {
            return Err(CoordinatorError::Conflict(format!(
                "enrolled node reported NodeId {} instead of expected {}",
                ident.node_id, req.expected_node_id
            )));
        }
        self.remote_client
            .check_health(&endpoint, &token, req.expected_node_id)
            .await?;
        let cap = self.remote_client.get_capacity(&endpoint, &token).await?;
        self.check_freshness(&cap)?;
        if cap.node_id != req.expected_node_id {
            return Err(CoordinatorError::Conflict(
                "node capacity response NodeId mismatch".to_owned(),
            ));
        }

        self.repo
            .enroll_node(
                ident.node_id,
                display_name,
                &endpoint,
                &req.outbound_credential_ref,
                ident.protocol_version,
                cap.configured_quota_bytes,
                req.failure_domain.as_deref(),
                cap.managed_payload_bytes,
                cap.allocatable_bytes,
            )
            .await
    }

    /// Lists registered storage nodes with bounded pagination.
    pub async fn list_nodes(
        &self,
        limit: Option<u32>,
        offset: Option<u32>,
    ) -> Result<meshdrive_protocol::NodeListResponse, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        let limit = validate_page_limit(limit)?;
        let offset = offset.unwrap_or(0);
        self.repo
            .list_nodes(self.health_stale_after_secs, limit, offset)
            .await
    }

    /// Inspects one registered storage node.
    pub async fn get_node(
        &self,
        node_id: meshdrive_core::NodeId,
    ) -> Result<meshdrive_protocol::NodeSummary, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        self.repo
            .get_node(self.health_stale_after_secs, node_id)
            .await
    }

    /// Returns a cluster-wide summary.
    pub async fn cluster_summary(
        &self,
    ) -> Result<meshdrive_protocol::ClusterSummaryResponse, CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        self.repo
            .cluster_summary(
                self.storage_mode,
                self.health_stale_after_secs,
                self.default_rf,
            )
            .await
    }

    /// Polls all non-retired storage nodes once, updating observed health and capacity.
    pub async fn poll_nodes_once(&self) -> Result<(), CoordinatorError> {
        let _op_guard = self.tracker.try_enter()?;
        let nodes = self.repo.list_pollable_nodes().await?;
        use futures_util::TryStreamExt;
        futures_util::stream::iter(nodes)
            .map(|(id, endpoint, credential, epoch)| async move {
                if !self.tracker.is_admitting() {
                    return Ok(());
                }
                let observation = async {
                    let endpoint = self
                        .remote_client
                        .endpoint(&endpoint, self.allow_docker_node_endpoints)?;
                    if self.credentials.join(id.to_string()) != std::path::Path::new(&credential) {
                        return Err(CoordinatorError::InvalidInput(
                            "invalid node credential reference".into(),
                        ));
                    }
                    let token =
                        crate::cluster::read_credential(credential, self.cipher.is_some()).await?;
                    let identity = self.remote_client.get_identity(&endpoint, &token).await?;
                    if identity.node_id != id {
                        return Err(CoordinatorError::Conflict("identity mismatch".into()));
                    }
                    self.remote_client
                        .check_health(&endpoint, &token, id)
                        .await?;
                    let cap = self.remote_client.get_capacity(&endpoint, &token).await?;
                    self.check_freshness(&cap)?;
                    if cap.node_id != id {
                        return Err(CoordinatorError::Conflict(
                            "capacity identity mismatch".into(),
                        ));
                    }
                    Ok(cap)
                }
                .await;
                match observation {
                    Ok(cap) => self.repo.record_health_success(id, &cap, epoch).await,
                    Err(e) => {
                        self.repo
                            .record_health_failure(
                                id,
                                self.health_failure_threshold,
                                &e.to_string(),
                            )
                            .await
                    }
                }
            })
            .buffer_unordered(8)
            .try_collect::<Vec<_>>()
            .await?;
        Ok(())
    }
}

/// Ensures an upload dropped/cancelled before terminal state is safely aborted in SQLite
/// while holding an [`OperationGuard`] so singleton ownership is preserved during cleanup.
struct UploadCleanupGuard {
    upload_id: UploadId,
    repo: MetadataRepository,
    tracker: Arc<LifecycleController>,
    finished: bool,
}

impl Drop for UploadCleanupGuard {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let upload_id = self.upload_id;
        let repo = self.repo.clone();
        let op_guard = self.tracker.enter();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _op_guard = op_guard;
                if let Err(err) = repo
                    .mark_upload_terminal_failure(
                        upload_id,
                        "ABORTED",
                        "UPLOAD_CANCELLED",
                        "upload cancelled before commit",
                    )
                    .await
                {
                    tracing::error!(
                        error = %err,
                        upload_id = %upload_id,
                        "failed to abort cancelled upload"
                    );
                }
            });
        }
    }
}

/// Ensures concurrent waiters for a `CREATING` chunk are woken if the creator errors or is cancelled.
struct ClaimWaiterGuard<'a> {
    services: &'a CoordinatorServices,
    digest: PlaintextDigest,
    disarmed: bool,
}

impl Drop for ClaimWaiterGuard<'_> {
    fn drop(&mut self) {
        if !self.disarmed {
            self.disarmed = true;
            self.services.notify_and_remove_waiter(self.digest);
        }
    }
}

fn validate_page_limit(limit: Option<u32>) -> Result<u32, CoordinatorError> {
    let l = limit.unwrap_or(50);
    if l == 0 || l > MAX_PAGE_LIMIT {
        return Err(CoordinatorError::InvalidInput(format!(
            "pagination limit ({l}) must be between 1 and {MAX_PAGE_LIMIT}"
        )));
    }
    Ok(l)
}

fn decode(
    cipher: Option<&crate::crypto::Cipher>,
    chunk: &crate::metadata::DownloadChunkRef,
    raw: &[u8],
) -> Result<zeroize::Zeroizing<Vec<u8>>, CoordinatorError> {
    match cipher {
        Some(key) => key.open(
            crate::crypto::Context {
                chunk: chunk.chunk_id,
                generation: chunk.generation_id,
                digest: chunk.plaintext_digest,
                len: chunk.plaintext_length.as_u64(),
            },
            raw,
        ),
        None => Ok(zeroize::Zeroizing::new(decode_dev_payload(raw)?.to_vec())),
    }
}
