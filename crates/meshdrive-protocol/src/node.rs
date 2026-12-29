//! Shared internal storage-node (`/internal/v1/`) and coordinator node-management
//! (`/api/v1/nodes`, `/api/v1/cluster`) wire contracts.

use meshdrive_core::{ByteCount, ChunkGenerationId, NodeId, PayloadDigest};
use serde::{Deserialize, Serialize};

/// Response from `GET /internal/v1/identity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeIdentityResponse {
    /// Persistent storage-node identity.
    pub node_id: NodeId,
    /// Human-readable node name.
    pub node_name: String,
    /// Protocol version supported by the node.
    pub protocol_version: u16,
    /// Supported opaque payload format identifiers.
    pub supported_payload_formats: Vec<String>,
}

/// Response from `GET /internal/v1/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeHealthResponse {
    /// Persistent storage-node identity.
    pub node_id: NodeId,
    /// Health status string (`"ok"`).
    pub status: String,
    /// Protocol version supported by the node.
    pub protocol_version: u16,
    /// Node process uptime in seconds.
    pub uptime_secs: u64,
    /// Currently active write operations.
    pub active_writes: usize,
    /// Currently active read operations.
    pub active_reads: usize,
}

/// Response from `GET /internal/v1/capacity`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCapacityResponse {
    /// Persistent storage-node identity.
    pub node_id: NodeId,
    /// Configured storage quota in bytes.
    pub configured_quota_bytes: ByteCount,
    /// Total bytes of committed managed payloads.
    pub managed_payload_bytes: ByteCount,
    /// Bytes currently in staging.
    pub staging_bytes: ByteCount,
    /// Bytes currently reserved by in-flight writes.
    pub reserved_bytes: ByteCount,
    /// Total bytes on the underlying filesystem.
    pub filesystem_total_bytes: ByteCount,
    /// Available bytes on the underlying filesystem.
    pub filesystem_available_bytes: ByteCount,
    /// Effective allocatable bytes after quota, reservations, and safety reserve.
    pub allocatable_bytes: ByteCount,
    /// RFC-3339 observation timestamp.
    pub observed_at: String,
}

/// Response from `PUT /internal/v1/chunks/{generation_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadWriteResponse {
    /// Target chunk generation identifier.
    pub generation_id: ChunkGenerationId,
    /// Persisted payload length in bytes.
    pub payload_length: ByteCount,
    /// Persisted payload BLAKE3 digest.
    pub payload_digest: PayloadDigest,
    /// `true` if newly created (HTTP 201), `false` if identical payload already existed (HTTP 200).
    pub created: bool,
}

/// Metadata-only inspection response (used by `HEAD` headers or internal inspection).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadInspectionResponse {
    /// Target chunk generation identifier.
    pub generation_id: ChunkGenerationId,
    /// Whether the payload file exists on disk.
    pub exists: bool,
    /// Observed file length in bytes (does not imply digest verification).
    pub observed_length: Option<ByteCount>,
}

/// Classification of a physical payload verification check on a storage node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NodePayloadVerificationStatus {
    /// Payload exists, length matches, and BLAKE3 digest matches.
    Valid,
    /// Payload file is missing.
    Missing,
    /// Observed length does not match expected length.
    LengthMismatch,
    /// Observed BLAKE3 digest does not match expected digest.
    DigestMismatch,
    /// Filesystem entry is not a regular file or is otherwise invalid.
    InvalidObject,
    /// Unexpected I/O error while reading or verifying.
    IoError,
}

/// Request body for `POST /internal/v1/chunks/{generation_id}/verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadVerifyRequest {
    /// Expected payload length in bytes.
    pub expected_length: ByteCount,
    /// Expected BLAKE3 payload digest.
    pub expected_digest: PayloadDigest,
}

/// Response from `POST /internal/v1/chunks/{generation_id}/verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadVerificationResponse {
    /// Target chunk generation identifier.
    pub generation_id: ChunkGenerationId,
    /// Verification outcome.
    pub status: NodePayloadVerificationStatus,
    /// Observed length in bytes, if readable.
    pub observed_length: Option<ByteCount>,
    /// Observed BLAKE3 digest, if computed.
    pub observed_digest: Option<PayloadDigest>,
    /// Human-readable diagnostic summary.
    pub message: String,
}

/// Administrator-configured operational intent for a storage node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NodeOperationalIntent {
    /// Eligible for new writes when healthy.
    Active,
    /// Readable, but excluded from new write placement.
    Draining,
    /// Retired from active cluster participation.
    Retired,
}

/// Coordinator-observed health state for a storage node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NodeObservedHealth {
    /// Newly enrolled; awaiting or undergoing initial health confirmation.
    Registered,
    /// Reachable, compatible protocol, and responding normally.
    Healthy,
    /// Recent health poll failed; within failure threshold or temporarily unreachable.
    Unreachable,
    /// Exceeded consecutive failure threshold or stale observation.
    Offline,
}

/// Request body for `POST /api/v1/nodes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollNodeRequest {
    /// Expected persistent [`NodeId`] of the storage node.
    pub expected_node_id: NodeId,
    /// Operator-assigned display name.
    pub display_name: String,
    /// Base HTTP URL of the storage node (e.g. `http://127.0.0.1:9001`).
    pub endpoint_url: String,
    /// Path or reference to the outbound bearer credential file on the coordinator.
    pub outbound_credential_ref: String,
    /// Optional failure-domain label.
    pub failure_domain: Option<String>,
}

/// Public summary of a registered storage node (never includes credentials).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSummary {
    /// Healthy, non-retired observation inside the coordinator freshness window.
    #[serde(default)]
    pub capacity_fresh: bool,
    /// Coordinator placement bytes in RESERVED state, excluding in-flight writes.
    #[serde(default)]
    pub reserved_bytes: Option<ByteCount>,
    /// Operator-provided common failure boundary, if known.
    pub failure_domain: Option<String>,
    /// Persistent node identity.
    pub node_id: NodeId,
    /// Display name.
    pub display_name: String,
    /// Validated endpoint URL.
    pub endpoint_url: String,
    /// Operational intent.
    pub operational_intent: NodeOperationalIntent,
    /// Observed health state.
    pub observed_health: NodeObservedHealth,
    /// Protocol version reported by the node.
    pub protocol_version: u16,
    /// Configured quota in bytes.
    pub configured_quota_bytes: ByteCount,
    /// Last observed allocatable bytes, if known.
    pub allocatable_bytes: Option<ByteCount>,
    /// Last observed managed payload bytes, if known.
    pub managed_payload_bytes: Option<ByteCount>,
    /// Last successful health observation timestamp (RFC-3339).
    pub last_seen_at: Option<String>,
    /// Consecutive failed health polls.
    pub consecutive_failures: u32,
    /// Sanitized diagnostic message from last failure, if any.
    pub last_error: Option<String>,
}

/// Paginated response from `GET /api/v1/nodes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeListResponse {
    /// Registered storage nodes.
    pub nodes: Vec<NodeSummary>,
    /// Page limit.
    pub limit: u32,
    /// Page offset.
    pub offset: u32,
    /// Total registered nodes.
    pub total: u64,
}

/// Response from `GET /api/v1/cluster`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterSummaryResponse {
    /// Absent on older coordinators.
    #[serde(default)]
    pub pool: Option<StoragePool>,
    /// Latest maintenance observations, populated for secure clusters.
    #[serde(default)]
    pub recovery: RecoverySummary,
    /// Counts for distinct generations referenced by live files.
    #[serde(default)]
    pub replication: ReplicationSummary,
    /// Operating mode (`"local_development"` or `"remote_cluster"`).
    pub storage_mode: String,
    /// Total registered nodes.
    pub total_nodes: u64,
    /// Nodes with `ACTIVE` intent and `HEALTHY` observed health.
    pub eligible_nodes: u64,
    /// Nodes currently `UNREACHABLE` or `OFFLINE`.
    pub unavailable_nodes: u64,
    /// Default replication factor for new uploads.
    pub effective_replication_factor: u16,
}

/// Durable receipts, last observations and outstanding byte charges.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicationSummary {
    /// Distinct referenced remote generations.
    pub generations: u64,
    /// Generations with too few historical receipts.
    pub under_replicated: u64,
    /// Generations below the recent live verification target.
    pub insufficient_recent_verification: u64,
    /// Generations with no recently verified live copy.
    pub no_observed_readable_copy: u64,
    /// Generations below the target number of known domains.
    pub reduced_domain_diversity: u64,
    /// Historical durable receipts.
    pub confirmed: u64,
    /// Owners offline or unreachable.
    pub unreachable: u64,
    /// Owners with stale or inconclusive checks.
    pub unknown: u64,
    /// Last reported missing.
    pub missing: u64,
    /// Last reported corrupt.
    pub corrupt: u64,
    /// Charged before dispatch.
    pub reserved_bytes: u64,
    /// Charged during dispatch.
    pub writing_bytes: u64,
    /// Confirmed pending fresh telemetry.
    pub unsettled_bytes: u64,
    /// Charged despite ambiguous outcomes.
    pub uncertain_bytes: u64,
}

/// Persistent scheduler and active protection counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoverySummary {
    /// Queued generations.
    pub pending: i64,
    /// Live claims.
    pub running: i64,
    /// Transient failures with deferred eligibility.
    pub retry_wait: i64,
    /// Jobs awaiting capacity or a verified source.
    pub blocked: i64,
    /// Historical successful jobs.
    pub completed: i64,
    /// Draining nodes.
    pub draining: i64,
    /// Referenced generations with insufficient available active nodes.
    pub degraded: i64,
    /// Generations with more verified active replicas than required.
    pub excess: i64,
    /// Outstanding repair charges, including uncertain writes.
    pub reserved_bytes: i64,
    /// Unix time of the last completed generation inspection.
    pub last_scrub: Option<i64>,
    /// Number of generation inspections, including repeats.
    pub checked: i64,
}

/// Snapshot across non-retired nodes, with no speculative reclaim.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoragePool {
    /// Sum of configured quotas, including disconnected nodes.
    pub configured_bytes: u64,
    /// Quota on freshly observed healthy nodes, including draining nodes.
    pub reachable_bytes: u64,
    /// Quota on eligible nodes with positive allocatable space.
    pub eligible_bytes: u64,
    /// Last managed payload totals on freshly observed healthy nodes only.
    pub observed_payload_bytes: u64,
    /// Remaining placement budget after coordinator charges.
    pub allocatable_bytes: u64,
    /// Sizes of committed files, counting shared data once per reference.
    pub logical_bytes: u64,
    /// Eligible distinct non-null operator labels.
    pub eligible_domains: u64,
    /// Healthy nodes whose capacity is outside the observation window.
    pub stale_nodes: u64,
}
