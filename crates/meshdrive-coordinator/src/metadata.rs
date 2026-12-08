//! Parameterized SQLite metadata repository and startup reconciliation.
//!
//! Uses `sqlx` runtime parameterized queries with `WAL` mode, `synchronous = FULL`,
//! `foreign_keys = ON`, and `busy_timeout = 5000ms` applied to every pooled connection.
//! Write transactions are kept strictly short and never span filesystem I/O.

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use meshdrive_core::{
    ByteCount, ChunkGenerationId, ChunkId, ChunkSize, FileId, PayloadDigest, PlaintextDigest,
    UploadId,
};
use meshdrive_protocol::{
    FileInspectResponse, FileListResponse, FileMetadata, ManifestEntrySummary,
    TransferListResponse, UploadStatus,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::error::CoordinatorError;

/// Payload format identifier stored in SQLite for Phase 3 development payloads.
pub const DEV_PAYLOAD_FORMAT: &str = "development_plaintext_v1";

/// Result of attempting to claim or resolve a canonical chunk by `PlaintextDigest`.
#[derive(Debug, Clone)]
pub enum ChunkResolution {
    /// An `ACTIVE` canonical chunk and generation already exist.
    Active {
        /// Canonical chunk ID.
        chunk_id: ChunkId,
        /// Active physical generation ID.
        generation_id: ChunkGenerationId,
        /// Plaintext byte length.
        plaintext_length: ByteCount,
        /// Encrypted/dev payload digest.
        payload_digest: PayloadDigest,
        /// Physical payload byte length.
        payload_length: ByteCount,
    },
    /// This upload won the creation claim and must persist `generation_id`.
    ClaimedBySelf {
        /// Claimed chunk ID.
        chunk_id: ChunkId,
        /// Assigned generation ID.
        generation_id: ChunkGenerationId,
        /// Unique claim attempt ID.
        claim_attempt_id: Uuid,
    },
    /// Another active upload currently holds a non-expired `CREATING` claim.
    ClaimedByOther,
}

/// Result of resolving an `Idempotency-Key` before starting an upload.
#[derive(Debug, Clone)]
pub enum IdempotencyLookup {
    /// No prior upload exists for this key; a new `RECEIVING` row was inserted.
    StartedNew(UploadId),
    /// A prior upload with the same key and fingerprint already committed.
    AlreadyCommitted(FileMetadata),
    /// A prior upload with the same key is still in progress.
    InProgress(UploadId),
}

/// Authoritative SQLite metadata store for the coordinator.
#[derive(Debug, Clone)]
pub struct MetadataRepository {
    pool: SqlitePool,
    write_gate: Arc<Mutex<()>>,
}

/// Minimal chunk descriptor used during download and verification.
#[derive(Debug, Clone)]
pub struct DownloadChunkRef {
    /// Zero-based chunk index.
    pub chunk_index: u64,
    /// Logical chunk ID.
    pub chunk_id: ChunkId,
    /// Physical generation ID.
    pub generation_id: ChunkGenerationId,
    /// Plaintext offset.
    pub plaintext_offset: ByteCount,
    /// Plaintext byte length.
    pub plaintext_length: ByteCount,
    /// Plaintext BLAKE3 digest.
    pub plaintext_digest: PlaintextDigest,
    /// Physical payload BLAKE3 digest.
    pub payload_digest: PayloadDigest,
    /// Physical payload byte length.
    pub payload_length: ByteCount,
}

impl MetadataRepository {
    /// Opens SQLite at `<state_dir>/metadata.db`, applies durability PRAGMAs to every
    /// connection, and runs embedded migrations.
    pub async fn open(
        state_dir: &Path,
        max_connections: u32,
        busy_timeout_ms: u64,
    ) -> Result<Self, CoordinatorError> {
        let db_path = state_dir.join("metadata.db");
        let opts = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .foreign_keys(true)
            .busy_timeout(Duration::from_millis(busy_timeout_ms));

        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .connect_with(opts)
            .await?;

        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "database migration failed");
                CoordinatorError::Internal("database migration failed".to_owned())
            })?;

        Ok(Self {
            pool,
            write_gate: Arc::new(Mutex::new(())),
        })
    }

    /// Returns a reference to the underlying [`SqlitePool`] (primarily for tests/health).
    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Closes the connection pool cleanly.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// Ensures singleton `cluster_settings` row exists and matches configured chunk size.
    pub async fn ensure_cluster_settings(
        &self,
        chunk_size: ChunkSize,
    ) -> Result<(), CoordinatorError> {
        let now = now_rfc3339();
        let cs_i64 = chunk_size.as_byte_count().to_sqlite_i64()?;
        let cluster_id = Uuid::new_v4().hyphenated().to_string();

        sqlx::query(
            "INSERT INTO cluster_settings (id, cluster_id, chunk_size_bytes, payload_format, created_at, updated_at)
             VALUES (1, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO NOTHING",
        )
        .bind(&cluster_id)
        .bind(cs_i64)
        .bind(DEV_PAYLOAD_FORMAT)
        .bind(&now)
        .bind(&now)
        .execute(&self.pool)
        .await?;

        let row = sqlx::query(
            "SELECT chunk_size_bytes, payload_format FROM cluster_settings WHERE id = 1",
        )
        .fetch_one(&self.pool)
        .await?;
        let persisted_cs: i64 = row.try_get("chunk_size_bytes")?;
        let persisted_fmt: String = row.try_get("payload_format")?;
        if persisted_cs != cs_i64 {
            return Err(CoordinatorError::InvalidInput(format!(
                "configured chunk_size_bytes ({cs_i64}) does not match persisted cluster setting ({persisted_cs})"
            )));
        }
        if persisted_fmt != DEV_PAYLOAD_FORMAT {
            return Err(CoordinatorError::InvalidInput(format!(
                "persisted payload_format ({persisted_fmt}) is incompatible with Phase 3 ({DEV_PAYLOAD_FORMAT})"
            )));
        }
        Ok(())
    }

    /// Reconciles interrupted uploads and unfinished creation claims on startup.
    pub async fn reconcile_on_startup(&self) -> Result<(u64, u64), CoordinatorError> {
        let now = now_rfc3339();
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;

        let aborted_uploads = sqlx::query(
            "UPDATE uploads
             SET state = 'ABORTED',
                 error_code = 'COORDINATOR_RESTARTED',
                 error_message = 'coordinator restarted before upload committed',
                 updated_at = ?
             WHERE state IN ('PENDING', 'RECEIVING', 'COMMITTING')",
        )
        .bind(&now)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        sqlx::query(
            "DELETE FROM upload_chunks
             WHERE upload_id IN (SELECT upload_id FROM uploads WHERE state IN ('ABORTED', 'FAILED'))",
        )
        .execute(&mut *tx)
        .await?;

        let retired_claims = sqlx::query(
            "UPDATE chunks
             SET state = 'RETIRED',
                 claim_upload_id = NULL,
                 claim_attempt_id = NULL,
                 expected_generation_id = NULL,
                 claim_expires_at = NULL,
                 updated_at = ?
             WHERE state = 'CREATING'",
        )
        .bind(&now)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        sqlx::query("UPDATE chunk_generations SET state = 'RETIRED' WHERE state = 'CREATING'")
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok((aborted_uploads, retired_claims))
    }

    /// Creates a new upload row or resolves an existing `Idempotency-Key`.
    pub async fn begin_upload(
        &self,
        target_file_name: &str,
        expected_size: Option<ByteCount>,
        idempotency_key: Option<&str>,
        request_fingerprint: Option<&str>,
    ) -> Result<IdempotencyLookup, CoordinatorError> {
        let now = now_rfc3339();
        let expected_i64 = expected_size.map(|b| b.to_sqlite_i64()).transpose()?;
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;

        if let Some(key) = idempotency_key {
            let existing = sqlx::query(
                "SELECT upload_id, request_fingerprint, state, committed_file_id
                 FROM uploads WHERE idempotency_key = ?",
            )
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?;

            if let Some(row) = existing {
                let upload_id = parse_upload_id(row.try_get("upload_id")?)?;
                let stored_fp: Option<String> = row.try_get("request_fingerprint")?;
                let state: String = row.try_get("state")?;
                let committed_file_id: Option<String> = row.try_get("committed_file_id")?;

                if stored_fp.as_deref() != request_fingerprint {
                    return Err(CoordinatorError::IdempotencyConflict(
                        "idempotency key reused with conflicting request metadata".to_owned(),
                    ));
                }

                match state.as_str() {
                    "COMMITTED" => {
                        let fid_str = committed_file_id.ok_or_else(|| {
                            CoordinatorError::IntegrityFailure(
                                "committed upload missing committed_file_id".to_owned(),
                            )
                        })?;
                        let file_id = parse_file_id(fid_str)?;
                        let meta =
                            fetch_file_metadata_tx(&mut tx, file_id)
                                .await?
                                .ok_or_else(|| {
                                    CoordinatorError::IntegrityFailure(
                                        "committed upload references missing file".to_owned(),
                                    )
                                })?;
                        tx.commit().await?;
                        return Ok(IdempotencyLookup::AlreadyCommitted(meta));
                    }
                    "PENDING" | "RECEIVING" | "COMMITTING" => {
                        tx.commit().await?;
                        return Ok(IdempotencyLookup::InProgress(upload_id));
                    }
                    "FAILED" | "ABORTED" => {
                        return Err(CoordinatorError::IdempotencyConflict(format!(
                            "previous upload {upload_id} with this idempotency key ended in {state}; use a new Idempotency-Key"
                        )));
                    }
                    other => {
                        return Err(CoordinatorError::IntegrityFailure(format!(
                            "unknown persisted upload state: {other}"
                        )));
                    }
                }
            }
        }

        // Fail early if an active committed file already has this name (unless an idempotency retry matched above).
        let name_taken =
            sqlx::query("SELECT 1 FROM files WHERE name = ? AND state = 'COMMITTED' LIMIT 1")
                .bind(target_file_name)
                .fetch_optional(&mut *tx)
                .await?
                .is_some();
        if name_taken {
            return Err(CoordinatorError::Conflict(format!(
                "an active file named '{target_file_name}' already exists"
            )));
        }

        let upload_id = UploadId::new();
        sqlx::query(
            "INSERT INTO uploads (
                upload_id, idempotency_key, request_fingerprint, target_file_name,
                expected_size_bytes, bytes_received, state, created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, 0, 'RECEIVING', ?, ?)",
        )
        .bind(upload_id.to_string())
        .bind(idempotency_key)
        .bind(request_fingerprint)
        .bind(target_file_name)
        .bind(expected_i64)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(IdempotencyLookup::StartedNew(upload_id))
    }

    /// Updates `bytes_received` on an in-progress upload.
    pub async fn update_upload_progress(
        &self,
        upload_id: UploadId,
        bytes_received: ByteCount,
    ) -> Result<(), CoordinatorError> {
        let now = now_rfc3339();
        let bytes_i64 = bytes_received.to_sqlite_i64()?;
        let _gate = self.write_gate.lock().await;
        sqlx::query(
            "UPDATE uploads SET bytes_received = ?, updated_at = ?
             WHERE upload_id = ? AND state = 'RECEIVING'",
        )
        .bind(bytes_i64)
        .bind(&now)
        .bind(upload_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Marks an upload `FAILED` or `ABORTED` (only if not already `COMMITTED`).
    pub async fn mark_upload_terminal_failure(
        &self,
        upload_id: UploadId,
        state: &str,
        error_code: &str,
        error_message: &str,
    ) -> Result<(), CoordinatorError> {
        let now = now_rfc3339();
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE uploads
             SET state = ?, error_code = ?, error_message = ?, updated_at = ?
             WHERE upload_id = ? AND state IN ('PENDING', 'RECEIVING', 'COMMITTING')",
        )
        .bind(state)
        .bind(error_code)
        .bind(error_message)
        .bind(&now)
        .bind(upload_id.to_string())
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM upload_chunks WHERE upload_id = ?")
            .bind(upload_id.to_string())
            .execute(&mut *tx)
            .await?;

        // Release any CREATING claims still owned by this failed upload.
        sqlx::query(
            "UPDATE chunks
             SET state = 'RETIRED',
                 claim_upload_id = NULL,
                 claim_attempt_id = NULL,
                 expected_generation_id = NULL,
                 claim_expires_at = NULL,
                 updated_at = ?
             WHERE claim_upload_id = ? AND state = 'CREATING'",
        )
        .bind(&now)
        .bind(upload_id.to_string())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Atomically looks up an `ACTIVE` canonical chunk or claims `CREATING` ownership.
    pub async fn claim_or_resolve_chunk(
        &self,
        upload_id: UploadId,
        plaintext_digest: PlaintextDigest,
        plaintext_length: ByteCount,
        claim_lease_secs: i64,
    ) -> Result<ChunkResolution, CoordinatorError> {
        let now_dt = Utc::now();
        let now = now_dt.to_rfc3339();
        let expires = (now_dt + chrono::Duration::seconds(claim_lease_secs)).to_rfc3339();
        let len_i64 = plaintext_length.to_sqlite_i64()?;
        let digest_str = plaintext_digest.to_string();

        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;
        let existing = sqlx::query(
            "SELECT chunk_id, plaintext_length, active_generation_id, state, claim_expires_at
             FROM chunks WHERE plaintext_digest = ?",
        )
        .bind(&digest_str)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(row) = existing {
            let chunk_id = parse_chunk_id(row.try_get("chunk_id")?)?;
            let db_len = ByteCount::from_sqlite_i64(row.try_get("plaintext_length")?)?;
            if db_len != plaintext_length {
                return Err(CoordinatorError::IntegrityFailure(
                    "plaintext digest matched chunk with different length".to_owned(),
                ));
            }
            let state: String = row.try_get("state")?;
            if state == "ACTIVE" {
                let gen_id_str: String = row
                    .try_get::<Option<String>, _>("active_generation_id")?
                    .ok_or_else(|| {
                        CoordinatorError::IntegrityFailure(
                            "ACTIVE chunk missing active_generation_id".to_owned(),
                        )
                    })?;
                let gen_id = parse_generation_id(gen_id_str)?;
                let gen_row = sqlx::query(
                    "SELECT payload_digest, payload_length, state
                     FROM chunk_generations WHERE generation_id = ? AND chunk_id = ?",
                )
                .bind(gen_id.to_string())
                .bind(chunk_id.to_string())
                .fetch_one(&mut *tx)
                .await?;
                let gen_state: String = gen_row.try_get("state")?;
                if gen_state != "ACTIVE" {
                    return Err(CoordinatorError::IntegrityFailure(
                        "active_generation_id is not ACTIVE".to_owned(),
                    ));
                }
                let p_dig = parse_payload_digest(
                    gen_row
                        .try_get::<Option<String>, _>("payload_digest")?
                        .ok_or_else(|| {
                            CoordinatorError::IntegrityFailure(
                                "ACTIVE generation missing payload_digest".to_owned(),
                            )
                        })?,
                )?;
                let p_len = ByteCount::from_sqlite_i64(
                    gen_row
                        .try_get::<Option<i64>, _>("payload_length")?
                        .ok_or_else(|| {
                            CoordinatorError::IntegrityFailure(
                                "ACTIVE generation missing payload_length".to_owned(),
                            )
                        })?,
                )?;
                tx.commit().await?;
                return Ok(ChunkResolution::Active {
                    chunk_id,
                    generation_id: gen_id,
                    plaintext_length: db_len,
                    payload_digest: p_dig,
                    payload_length: p_len,
                });
            }

            let expired = row
                .try_get::<Option<String>, _>("claim_expires_at")?
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .is_some_and(|exp| exp.with_timezone(&Utc) <= now_dt);

            if state == "CREATING" && !expired {
                tx.commit().await?;
                return Ok(ChunkResolution::ClaimedByOther);
            }

            // Take over RETIRED or expired CREATING claim with a fresh attempt + generation ID.
            let attempt_id = Uuid::new_v4();
            let gen_id = ChunkGenerationId::new();
            let updated = sqlx::query(
                "UPDATE chunks
                 SET state = 'CREATING',
                     claim_upload_id = ?,
                     claim_attempt_id = ?,
                     expected_generation_id = ?,
                     claim_expires_at = ?,
                     updated_at = ?
                 WHERE chunk_id = ? AND state IN ('RETIRED', 'CREATING')",
            )
            .bind(upload_id.to_string())
            .bind(attempt_id.hyphenated().to_string())
            .bind(gen_id.to_string())
            .bind(&expires)
            .bind(&now)
            .bind(chunk_id.to_string())
            .execute(&mut *tx)
            .await?
            .rows_affected();

            if updated == 0 {
                tx.commit().await?;
                return Ok(ChunkResolution::ClaimedByOther);
            }

            insert_creating_generation(&mut tx, chunk_id, gen_id, &now).await?;
            tx.commit().await?;
            return Ok(ChunkResolution::ClaimedBySelf {
                chunk_id,
                generation_id: gen_id,
                claim_attempt_id: attempt_id,
            });
        }

        let chunk_id = ChunkId::new();
        let gen_id = ChunkGenerationId::new();
        let attempt_id = Uuid::new_v4();

        let inserted = sqlx::query(
            "INSERT INTO chunks (
                chunk_id, plaintext_digest, plaintext_length, active_generation_id,
                claim_upload_id, claim_attempt_id, expected_generation_id, claim_expires_at,
                state, created_at, updated_at
             ) VALUES (?, ?, ?, NULL, ?, ?, ?, ?, 'CREATING', ?, ?)
             ON CONFLICT(plaintext_digest) DO NOTHING",
        )
        .bind(chunk_id.to_string())
        .bind(&digest_str)
        .bind(len_i64)
        .bind(upload_id.to_string())
        .bind(attempt_id.hyphenated().to_string())
        .bind(gen_id.to_string())
        .bind(&expires)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if inserted == 0 {
            tx.commit().await?;
            return Ok(ChunkResolution::ClaimedByOther);
        }

        insert_creating_generation(&mut tx, chunk_id, gen_id, &now).await?;
        tx.commit().await?;
        Ok(ChunkResolution::ClaimedBySelf {
            chunk_id,
            generation_id: gen_id,
            claim_attempt_id: attempt_id,
        })
    }

    /// Conditionally activates a `CREATING` generation only if the caller still owns the claim.
    pub async fn activate_claimed_generation(
        &self,
        chunk_id: ChunkId,
        generation_id: ChunkGenerationId,
        claim_attempt_id: Uuid,
        payload_digest: PayloadDigest,
        payload_length: ByteCount,
    ) -> Result<bool, CoordinatorError> {
        let now = now_rfc3339();
        let plen_i64 = payload_length.to_sqlite_i64()?;
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;

        let gen_updated = sqlx::query(
            "UPDATE chunk_generations
             SET state = 'ACTIVE', payload_digest = ?, payload_length = ?
             WHERE generation_id = ? AND chunk_id = ? AND state = 'CREATING'",
        )
        .bind(payload_digest.to_string())
        .bind(plen_i64)
        .bind(generation_id.to_string())
        .bind(chunk_id.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if gen_updated == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        let chunk_updated = sqlx::query(
            "UPDATE chunks
             SET state = 'ACTIVE',
                 active_generation_id = ?,
                 claim_upload_id = NULL,
                 claim_attempt_id = NULL,
                 expected_generation_id = NULL,
                 claim_expires_at = NULL,
                 updated_at = ?
             WHERE chunk_id = ?
               AND state = 'CREATING'
               AND claim_attempt_id = ?
               AND expected_generation_id = ?",
        )
        .bind(generation_id.to_string())
        .bind(&now)
        .bind(chunk_id.to_string())
        .bind(claim_attempt_id.hyphenated().to_string())
        .bind(generation_id.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if chunk_updated == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        tx.commit().await?;
        Ok(true)
    }

    /// Stages one ordered manifest entry in `upload_chunks`.
    pub async fn stage_upload_chunk(
        &self,
        upload_id: UploadId,
        chunk_index: u64,
        chunk_id: ChunkId,
        generation_id: ChunkGenerationId,
        offset: ByteCount,
        length: ByteCount,
    ) -> Result<(), CoordinatorError> {
        let idx_i64 = i64::try_from(chunk_index)
            .map_err(|_| CoordinatorError::Internal("index overflow".to_owned()))?;
        let off_i64 = offset.to_sqlite_i64()?;
        let len_i64 = length.to_sqlite_i64()?;

        let _gate = self.write_gate.lock().await;
        sqlx::query(
            "INSERT INTO upload_chunks (
                upload_id, chunk_index, chunk_id, generation_id, plaintext_offset, plaintext_length
             ) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(upload_id.to_string())
        .bind(idx_i64)
        .bind(chunk_id.to_string())
        .bind(generation_id.to_string())
        .bind(off_i64)
        .bind(len_i64)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Atomically commits `files`, `file_chunks`, and `uploads.state = 'COMMITTED'`.
    pub async fn commit_upload_to_file(
        &self,
        upload_id: UploadId,
        file_id: FileId,
        name: &str,
        total_size: ByteCount,
        file_digest: PlaintextDigest,
        chunk_size: ChunkSize,
    ) -> Result<FileMetadata, CoordinatorError> {
        let now = now_rfc3339();
        let size_i64 = total_size.to_sqlite_i64()?;
        let cs_i64 = chunk_size.as_byte_count().to_sqlite_i64()?;
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;

        let moved = sqlx::query(
            "UPDATE uploads SET state = 'COMMITTING', updated_at = ?
             WHERE upload_id = ? AND state = 'RECEIVING'",
        )
        .bind(&now)
        .bind(upload_id.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if moved == 0 {
            return Err(CoordinatorError::Conflict(
                "upload is no longer in RECEIVING state".to_owned(),
            ));
        }

        let insert_file = sqlx::query(
            "INSERT INTO files (
                file_id, name, size_bytes, file_plaintext_digest, chunk_size_bytes,
                effective_replication_factor, state, created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, 1, 'COMMITTED', ?, ?)",
        )
        .bind(file_id.to_string())
        .bind(name)
        .bind(size_i64)
        .bind(file_digest.to_string())
        .bind(cs_i64)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await;

        if let Err(sqlx::Error::Database(db_err)) = &insert_file
            && db_err.is_unique_violation()
        {
            return Err(CoordinatorError::Conflict(format!(
                "an active file named '{name}' already exists"
            )));
        }
        insert_file?;

        sqlx::query(
            "INSERT INTO file_chunks (file_id, chunk_index, chunk_id, generation_id, plaintext_offset, plaintext_length)
             SELECT ?, chunk_index, chunk_id, generation_id, plaintext_offset, plaintext_length
             FROM upload_chunks
             WHERE upload_id = ?
             ORDER BY chunk_index ASC",
        )
        .bind(file_id.to_string())
        .bind(upload_id.to_string())
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE uploads
             SET state = 'COMMITTED',
                 committed_file_id = ?,
                 bytes_received = ?,
                 updated_at = ?
             WHERE upload_id = ? AND state = 'COMMITTING'",
        )
        .bind(file_id.to_string())
        .bind(size_i64)
        .bind(&now)
        .bind(upload_id.to_string())
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM upload_chunks WHERE upload_id = ?")
            .bind(upload_id.to_string())
            .execute(&mut *tx)
            .await?;

        let meta = fetch_file_metadata_tx(&mut tx, file_id)
            .await?
            .ok_or_else(|| CoordinatorError::Internal("committed file vanished".to_owned()))?;
        tx.commit().await?;
        Ok(meta)
    }

    /// Lists `COMMITTED` files with bounded pagination and optional substring search.
    pub async fn list_files(
        &self,
        limit: u32,
        offset: u32,
        search: Option<&str>,
    ) -> Result<FileListResponse, CoordinatorError> {
        let limit_i64 = i64::from(limit);
        let offset_i64 = i64::from(offset);

        let (total_i64, rows) = if let Some(q) = search.filter(|s| !s.is_empty()) {
            let pattern = format!("%{}%", escape_like(q));
            let total: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM files WHERE state = 'COMMITTED' AND name LIKE ? ESCAPE '\\'",
            )
            .bind(&pattern)
            .fetch_one(&self.pool)
            .await?;

            let rows = sqlx::query(
                "SELECT f.*, (SELECT COUNT(*) FROM file_chunks fc WHERE fc.file_id = f.file_id) AS chunk_count
                 FROM files f
                 WHERE f.state = 'COMMITTED' AND f.name LIKE ? ESCAPE '\\'
                 ORDER BY f.created_at DESC, f.file_id ASC
                 LIMIT ? OFFSET ?",
            )
            .bind(&pattern)
            .bind(limit_i64)
            .bind(offset_i64)
            .fetch_all(&self.pool)
            .await?;
            (total, rows)
        } else {
            let total: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM files WHERE state = 'COMMITTED'")
                    .fetch_one(&self.pool)
                    .await?;

            let rows = sqlx::query(
                "SELECT f.*, (SELECT COUNT(*) FROM file_chunks fc WHERE fc.file_id = f.file_id) AS chunk_count
                 FROM files f
                 WHERE f.state = 'COMMITTED'
                 ORDER BY f.created_at DESC, f.file_id ASC
                 LIMIT ? OFFSET ?",
            )
            .bind(limit_i64)
            .bind(offset_i64)
            .fetch_all(&self.pool)
            .await?;
            (total, rows)
        };

        let mut files = Vec::with_capacity(rows.len());
        for row in rows {
            files.push(map_file_metadata_row(&row)?);
        }

        Ok(FileListResponse {
            files,
            limit,
            offset,
            total: u64::try_from(total_i64).unwrap_or(0),
        })
    }

    /// Inspects a file and up to `manifest_limit` ordered manifest entries.
    pub async fn inspect_file(
        &self,
        file_id: FileId,
        manifest_limit: u32,
    ) -> Result<FileInspectResponse, CoordinatorError> {
        let row = sqlx::query(
            "SELECT f.*, (SELECT COUNT(*) FROM file_chunks fc WHERE fc.file_id = f.file_id) AS chunk_count
             FROM files f WHERE f.file_id = ?",
        )
        .bind(file_id.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CoordinatorError::NotFound("file not found".to_owned()))?;

        let file = map_file_metadata_row(&row)?;
        let fetch_limit = i64::from(manifest_limit) + 1;
        let entry_rows = sqlx::query(
            "SELECT fc.chunk_index, fc.chunk_id, fc.generation_id, fc.plaintext_offset, fc.plaintext_length, c.plaintext_digest
             FROM file_chunks fc
             JOIN chunks c ON c.chunk_id = fc.chunk_id
             WHERE fc.file_id = ?
             ORDER BY fc.chunk_index ASC
             LIMIT ?",
        )
        .bind(file_id.to_string())
        .bind(fetch_limit)
        .fetch_all(&self.pool)
        .await?;

        let truncated = entry_rows.len() > manifest_limit as usize;
        let mut manifest_entries =
            Vec::with_capacity(entry_rows.len().min(manifest_limit as usize));
        for r in entry_rows.into_iter().take(manifest_limit as usize) {
            manifest_entries.push(ManifestEntrySummary {
                chunk_index: u64::try_from(r.try_get::<i64, _>("chunk_index")?).map_err(|_| {
                    CoordinatorError::IntegrityFailure("negative chunk_index".to_owned())
                })?,
                chunk_id: parse_chunk_id(r.try_get("chunk_id")?)?,
                generation_id: parse_generation_id(r.try_get("generation_id")?)?,
                plaintext_offset: ByteCount::from_sqlite_i64(r.try_get("plaintext_offset")?)?,
                plaintext_length: ByteCount::from_sqlite_i64(r.try_get("plaintext_length")?)?,
                plaintext_digest: parse_plaintext_digest(r.try_get("plaintext_digest")?)?,
            });
        }

        Ok(FileInspectResponse {
            file,
            manifest_entries,
            manifest_truncated: truncated,
        })
    }

    /// Resolves a `COMMITTED` file's metadata and complete ordered chunk references for download/verify.
    pub async fn get_committed_file_chunks(
        &self,
        file_id: FileId,
    ) -> Result<(FileMetadata, Vec<DownloadChunkRef>), CoordinatorError> {
        let mut tx = self.pool.begin().await?;
        let file = fetch_file_metadata_tx(&mut tx, file_id)
            .await?
            .ok_or_else(|| CoordinatorError::NotFound("file not found".to_owned()))?;
        if file.state != "COMMITTED" {
            return Err(CoordinatorError::NotFound(
                "file has been deleted".to_owned(),
            ));
        }

        let rows = sqlx::query(
            "SELECT fc.chunk_index, fc.chunk_id, fc.generation_id, fc.plaintext_offset, fc.plaintext_length,
                    c.plaintext_digest, cg.payload_digest, cg.payload_length
             FROM file_chunks fc
             JOIN chunks c ON c.chunk_id = fc.chunk_id
             JOIN chunk_generations cg ON cg.chunk_id = fc.chunk_id AND cg.generation_id = fc.generation_id
             WHERE fc.file_id = ?
             ORDER BY fc.chunk_index ASC",
        )
        .bind(file_id.to_string())
        .fetch_all(&mut *tx)
        .await?;

        tx.commit().await?;

        let mut chunks = Vec::with_capacity(rows.len());
        let mut expected_offset = ByteCount::ZERO;
        for (pos, r) in rows.iter().enumerate() {
            let chunk_index = u64::try_from(r.try_get::<i64, _>("chunk_index")?).map_err(|_| {
                CoordinatorError::IntegrityFailure("negative chunk_index".to_owned())
            })?;
            let plaintext_offset = ByteCount::from_sqlite_i64(r.try_get("plaintext_offset")?)?;
            let plaintext_length = ByteCount::from_sqlite_i64(r.try_get("plaintext_length")?)?;

            if chunk_index != pos as u64 || plaintext_offset != expected_offset {
                return Err(CoordinatorError::IntegrityFailure(
                    "manifest ordering or offset invariant violated in database".to_owned(),
                ));
            }
            expected_offset = expected_offset.checked_add(plaintext_length)?;

            let payload_digest = parse_payload_digest(
                r.try_get::<Option<String>, _>("payload_digest")?
                    .ok_or_else(|| {
                        CoordinatorError::IntegrityFailure(
                            "missing payload_digest on committed manifest".to_owned(),
                        )
                    })?,
            )?;
            let payload_length = ByteCount::from_sqlite_i64(
                r.try_get::<Option<i64>, _>("payload_length")?
                    .ok_or_else(|| {
                        CoordinatorError::IntegrityFailure(
                            "missing payload_length on committed manifest".to_owned(),
                        )
                    })?,
            )?;

            chunks.push(DownloadChunkRef {
                chunk_index,
                chunk_id: parse_chunk_id(r.try_get("chunk_id")?)?,
                generation_id: parse_generation_id(r.try_get("generation_id")?)?,
                plaintext_offset,
                plaintext_length,
                plaintext_digest: parse_plaintext_digest(r.try_get("plaintext_digest")?)?,
                payload_digest,
                payload_length,
            });
        }

        if expected_offset != file.size_bytes {
            return Err(CoordinatorError::IntegrityFailure(
                "manifest total size mismatch in database".to_owned(),
            ));
        }

        Ok((file, chunks))
    }

    /// Renames a `COMMITTED` file's logical metadata only.
    pub async fn rename_file(
        &self,
        file_id: FileId,
        new_name: &str,
    ) -> Result<FileMetadata, CoordinatorError> {
        let now = now_rfc3339();
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;

        let existing = fetch_file_metadata_tx(&mut tx, file_id)
            .await?
            .ok_or_else(|| CoordinatorError::NotFound("file not found".to_owned()))?;
        if existing.state != "COMMITTED" {
            return Err(CoordinatorError::NotFound(
                "file has been deleted".to_owned(),
            ));
        }

        let res = sqlx::query(
            "UPDATE files SET name = ?, updated_at = ? WHERE file_id = ? AND state = 'COMMITTED'",
        )
        .bind(new_name)
        .bind(&now)
        .bind(file_id.to_string())
        .execute(&mut *tx)
        .await;

        if let Err(sqlx::Error::Database(db_err)) = &res
            && db_err.is_unique_violation()
        {
            return Err(CoordinatorError::Conflict(format!(
                "an active file named '{new_name}' already exists"
            )));
        }
        res?;

        let updated = fetch_file_metadata_tx(&mut tx, file_id)
            .await?
            .ok_or_else(|| CoordinatorError::Internal("renamed file vanished".to_owned()))?;
        tx.commit().await?;
        Ok(updated)
    }

    /// Logically deletes a file (idempotent if already `DELETED`; never removes physical chunks).
    pub async fn soft_delete_file(
        &self,
        file_id: FileId,
    ) -> Result<FileMetadata, CoordinatorError> {
        let now = now_rfc3339();
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool.begin().await?;

        let existing = fetch_file_metadata_tx(&mut tx, file_id)
            .await?
            .ok_or_else(|| CoordinatorError::NotFound("file not found".to_owned()))?;

        if existing.state == "DELETED" {
            tx.commit().await?;
            return Ok(existing);
        }

        sqlx::query(
            "UPDATE files
             SET state = 'DELETED', deleted_at = ?, updated_at = ?
             WHERE file_id = ? AND state = 'COMMITTED'",
        )
        .bind(&now)
        .bind(&now)
        .bind(file_id.to_string())
        .execute(&mut *tx)
        .await?;

        let updated = fetch_file_metadata_tx(&mut tx, file_id)
            .await?
            .ok_or_else(|| CoordinatorError::Internal("deleted file vanished".to_owned()))?;
        tx.commit().await?;
        Ok(updated)
    }

    /// Fetches status of one upload operation.
    pub async fn get_upload_status(
        &self,
        upload_id: UploadId,
    ) -> Result<UploadStatus, CoordinatorError> {
        let row = sqlx::query("SELECT * FROM uploads WHERE upload_id = ?")
            .bind(upload_id.to_string())
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| CoordinatorError::NotFound("upload not found".to_owned()))?;
        map_upload_row(&row)
    }

    /// Lists upload operations with bounded pagination.
    pub async fn list_uploads(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<TransferListResponse, CoordinatorError> {
        let total_i64: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM uploads")
            .fetch_one(&self.pool)
            .await?;

        let rows = sqlx::query(
            "SELECT * FROM uploads ORDER BY created_at DESC, upload_id ASC LIMIT ? OFFSET ?",
        )
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(&self.pool)
        .await?;

        let mut transfers = Vec::with_capacity(rows.len());
        for row in rows {
            transfers.push(map_upload_row(&row)?);
        }

        Ok(TransferListResponse {
            transfers,
            limit,
            offset,
            total: u64::try_from(total_i64).unwrap_or(0),
        })
    }
}

async fn insert_creating_generation(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    chunk_id: ChunkId,
    gen_id: ChunkGenerationId,
    now: &str,
) -> Result<(), CoordinatorError> {
    sqlx::query(
        "INSERT INTO chunk_generations (
            generation_id, chunk_id, payload_format, payload_digest, payload_length, state, created_at
         ) VALUES (?, ?, ?, NULL, NULL, 'CREATING', ?)",
    )
    .bind(gen_id.to_string())
    .bind(chunk_id.to_string())
    .bind(DEV_PAYLOAD_FORMAT)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn fetch_file_metadata_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    file_id: FileId,
) -> Result<Option<FileMetadata>, CoordinatorError> {
    let row = sqlx::query(
        "SELECT f.*, (SELECT COUNT(*) FROM file_chunks fc WHERE fc.file_id = f.file_id) AS chunk_count
         FROM files f WHERE f.file_id = ?",
    )
    .bind(file_id.to_string())
    .fetch_optional(&mut **tx)
    .await?;
    row.as_ref().map(map_file_metadata_row).transpose()
}

fn map_file_metadata_row(row: &sqlx::sqlite::SqliteRow) -> Result<FileMetadata, CoordinatorError> {
    Ok(FileMetadata {
        file_id: parse_file_id(row.try_get("file_id")?)?,
        name: row.try_get("name")?,
        size_bytes: ByteCount::from_sqlite_i64(row.try_get("size_bytes")?)?,
        file_plaintext_digest: parse_plaintext_digest(row.try_get("file_plaintext_digest")?)?,
        chunk_size_bytes: u64::try_from(row.try_get::<i64, _>("chunk_size_bytes")?).map_err(
            |_| CoordinatorError::IntegrityFailure("negative chunk_size_bytes".to_owned()),
        )?,
        chunk_count: u64::try_from(row.try_get::<i64, _>("chunk_count")?)
            .map_err(|_| CoordinatorError::IntegrityFailure("negative chunk_count".to_owned()))?,
        effective_replication_factor: u16::try_from(
            row.try_get::<i64, _>("effective_replication_factor")?,
        )
        .map_err(|_| CoordinatorError::IntegrityFailure("invalid rf".to_owned()))?,
        state: row.try_get("state")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
        deleted_at: row.try_get("deleted_at")?,
    })
}

fn map_upload_row(row: &sqlx::sqlite::SqliteRow) -> Result<UploadStatus, CoordinatorError> {
    let expected = row
        .try_get::<Option<i64>, _>("expected_size_bytes")?
        .map(ByteCount::from_sqlite_i64)
        .transpose()?;
    let committed_file_id = row
        .try_get::<Option<String>, _>("committed_file_id")?
        .map(parse_file_id)
        .transpose()?;

    Ok(UploadStatus {
        upload_id: parse_upload_id(row.try_get("upload_id")?)?,
        target_file_name: row.try_get("target_file_name")?,
        expected_size_bytes: expected,
        bytes_received: ByteCount::from_sqlite_i64(row.try_get("bytes_received")?)?,
        state: row.try_get("state")?,
        committed_file_id,
        error_code: row.try_get("error_code")?,
        error_message: row.try_get("error_message")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn parse_file_id(s: String) -> Result<FileId, CoordinatorError> {
    FileId::from_str(&s)
        .map_err(|_| CoordinatorError::IntegrityFailure("corrupted file_id in database".to_owned()))
}
fn parse_upload_id(s: String) -> Result<UploadId, CoordinatorError> {
    UploadId::from_str(&s).map_err(|_| {
        CoordinatorError::IntegrityFailure("corrupted upload_id in database".to_owned())
    })
}
fn parse_chunk_id(s: String) -> Result<ChunkId, CoordinatorError> {
    ChunkId::from_str(&s).map_err(|_| {
        CoordinatorError::IntegrityFailure("corrupted chunk_id in database".to_owned())
    })
}
fn parse_generation_id(s: String) -> Result<ChunkGenerationId, CoordinatorError> {
    ChunkGenerationId::from_str(&s).map_err(|_| {
        CoordinatorError::IntegrityFailure("corrupted generation_id in database".to_owned())
    })
}
fn parse_plaintext_digest(s: String) -> Result<PlaintextDigest, CoordinatorError> {
    PlaintextDigest::from_str(&s).map_err(|_| {
        CoordinatorError::IntegrityFailure("corrupted plaintext_digest in database".to_owned())
    })
}
fn parse_payload_digest(s: String) -> Result<PayloadDigest, CoordinatorError> {
    PayloadDigest::from_str(&s).map_err(|_| {
        CoordinatorError::IntegrityFailure("corrupted payload_digest in database".to_owned())
    })
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}
