//! Shared Phase 3 client-facing REST API request and response contracts.

use meshdrive_core::{ByteCount, ChunkGenerationId, ChunkId, FileId, PlaintextDigest, UploadId};
use serde::{Deserialize, Serialize};

/// Liveness probe response (`GET /health`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    /// Service liveness string (`"ok"`).
    pub status: String,
    /// Wire protocol version.
    pub protocol_version: u16,
}

/// Readiness probe response (`GET /ready`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessResponse {
    /// Whether the coordinator has completed startup reconciliation and is ready.
    pub ready: bool,
    /// Whether the coordinator is running in unencrypted Phase 3 development mode.
    pub development_mode: bool,
    /// Active payload format identifier.
    pub payload_format: String,
    /// Effective replication factor (`1` in Phase 3 local-only mode).
    pub effective_replication_factor: u16,
}

/// Logical file metadata returned by `/api/v1/files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMetadata {
    /// Stable file identifier.
    pub file_id: FileId,
    /// Validated logical filename.
    pub name: String,
    /// Logical file size in bytes.
    pub size_bytes: ByteCount,
    /// Whole-file plaintext BLAKE3 digest.
    pub file_plaintext_digest: PlaintextDigest,
    /// Fixed chunk size used when ingesting this file.
    pub chunk_size_bytes: u64,
    /// Number of manifest chunks.
    pub chunk_count: u64,
    /// Effective replication factor (`1` in Phase 3 local mode).
    pub effective_replication_factor: u16,
    /// File lifecycle state (`COMMITTED` or `DELETED`).
    pub state: String,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
    /// RFC 3339 last-update timestamp.
    pub updated_at: String,
    /// RFC 3339 logical deletion timestamp, if deleted.
    pub deleted_at: Option<String>,
}

/// Paginated list of committed files (`GET /api/v1/files`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileListResponse {
    /// File records in the current page.
    pub files: Vec<FileMetadata>,
    /// Applied page limit.
    pub limit: u32,
    /// Applied page offset.
    pub offset: u32,
    /// Total matching committed files.
    pub total: u64,
}

/// Bounded manifest entry returned by `GET /api/v1/files/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntrySummary {
    /// Zero-based chunk index.
    pub chunk_index: u64,
    /// Logical chunk identifier.
    pub chunk_id: ChunkId,
    /// Immutable physical generation identifier.
    pub generation_id: ChunkGenerationId,
    /// Logical plaintext offset.
    pub plaintext_offset: ByteCount,
    /// Plaintext chunk byte length.
    pub plaintext_length: ByteCount,
    /// Plaintext BLAKE3 digest.
    pub plaintext_digest: PlaintextDigest,
}

/// Detailed file inspection response (`GET /api/v1/files/{id}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInspectResponse {
    /// File metadata.
    pub file: FileMetadata,
    /// Bounded manifest entries (up to configured inspect limit).
    pub manifest_entries: Vec<ManifestEntrySummary>,
    /// `true` if the manifest has more entries than returned.
    pub manifest_truncated: bool,
}

/// Request body for `PATCH /api/v1/files/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameFileRequest {
    /// New validated logical filename.
    pub name: String,
}

/// Integrity verification status for `POST /api/v1/files/{id}/verify`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationStatus {
    /// Remote evidence is insufficient to establish file integrity.
    Unavailable,
    /// Every chunk and the whole-file digest verified cleanly.
    Valid,
    /// One or more physical payloads are missing.
    Missing,
    /// One or more physical payloads or digests failed integrity verification.
    Corrupted,
    /// Database metadata violated an internal consistency invariant.
    Inconsistent,
}

/// Response body for `POST /api/v1/files/{id}/verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyFileResponse {
    /// Per-manifest-entry replica check totals, independent of file readability.
    #[serde(default)]
    pub replicas: ReplicaChecks,
    /// Verified file identifier.
    pub file_id: FileId,
    /// Overall verification outcome.
    pub status: VerificationStatus,
    /// Number of chunks verified before completion or first failure.
    pub verified_chunks: u64,
    /// Total chunks in the manifest.
    pub total_chunks: u64,
    /// Human-readable summary without internal filesystem paths.
    pub message: String,
}

/// Upload operation status returned by `/api/v1/transfers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadStatus {
    /// Upload operation identifier.
    pub upload_id: UploadId,
    /// Target logical filename.
    pub target_file_name: String,
    /// Declared expected size, if provided.
    pub expected_size_bytes: Option<ByteCount>,
    /// Bytes received and processed so far.
    pub bytes_received: ByteCount,
    /// Upload lifecycle state (`PENDING`, `RECEIVING`, `COMMITTING`, `COMMITTED`, `FAILED`, `ABORTED`).
    pub state: String,
    /// Committed file identifier, if `COMMITTED`.
    pub committed_file_id: Option<FileId>,
    /// Machine-readable error code if `FAILED` or `ABORTED`.
    pub error_code: Option<String>,
    /// Sanitized failure description if `FAILED` or `ABORTED`.
    pub error_message: Option<String>,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
    /// RFC 3339 update timestamp.
    pub updated_at: String,
}

/// Paginated list of upload operations (`GET /api/v1/transfers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferListResponse {
    /// Upload operations in the current page.
    pub transfers: Vec<UploadStatus>,
    /// Applied page limit.
    pub limit: u32,
    /// Applied page offset.
    pub offset: u32,
    /// Total upload operations.
    pub total: u64,
}

/// Counts of physical checks, including repeated manifest entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaChecks {
    /// Required copies per manifest entry.
    pub required: u16,
    /// Durable placements inspected.
    pub confirmed: u64,
    /// Successfully authenticated intact payloads.
    pub verified: u64,
    /// Absent payloads.
    pub missing: u64,
    /// Payloads failing integrity checks.
    pub corrupt: u64,
    /// Envelopes failing authenticated decoding.
    #[serde(default)]
    pub authentication_failed: u64,
    /// Failed connections and timeouts.
    pub unreachable: u64,
    /// Other inconclusive checks.
    pub unknown: u64,
    /// Entries with too few verified copies.
    pub below_requirement: u64,
}
