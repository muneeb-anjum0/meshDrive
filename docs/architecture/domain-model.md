# Domain Model

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Strong Domain Newtypes

To prevent identifier confusion (e.g., passing a `NodeId` where a `FileId` is expected), core identifiers and quantities are modeled as distinct validated types:

| Type | Underlying Representation | Validation / Invariant |
|---|---|---|
| `FileId` | UUIDv4 / UUIDv7 | Globally unique logical file identifier |
| `UploadId` | UUIDv4 / UUIDv7 | Unique per upload attempt; supports idempotency |
| `NodeId` | UUIDv4 | Stable across node restarts; generated once at node init |
| `ChunkId` | Canonical UUID or 32-byte digest wrapper | Identifies a logical canonical chunk |
| `ChunkGenerationId` | UUIDv4 | Globally unique immutable physical representation ID |
| `PlaintextDigest` | `[u8; 32]` (BLAKE3) | Hex-encoded 64-char lowercase string on wire/DB |
| `PayloadDigest` | `[u8; 32]` (BLAKE3) | Digest of the complete serialized encrypted envelope |
| `ByteCount` | `u64` | Non-negative byte count; checked arithmetic (`checked_add`/`checked_sub`) |
| `ReplicationFactor` | `NonZeroU16` (MVP: `1..=5`, default `2`) | Never zero; validated against cluster policy |

---

## 2. Core Entities

### `Cluster`
- **Purpose:** Global cluster settings and policy.
- **Attributes:** `cluster_id`, `default_replication_factor`, `chunk_size_bytes` (default `4_194_304` = 4 MiB), `health_grace_period_secs`, `gc_retention_secs`, `created_at`.

### `StorageNode`
- **Purpose:** Represents an enrolled independent storage daemon.
- **Identity:** `NodeId` (immutable).
- **Attributes:** `name`, `endpoint_url`, `credential_hash`, `failure_domain` (optional string), `configured_quota_bytes`, `operational_intent` (`ACTIVE | DRAINING | RETIRED`), `observed_health` (`REGISTERED | HEALTHY | UNREACHABLE | OFFLINE`), `protocol_version`, `created_at`, `updated_at`.
- **Note:** `operational_intent` and `observed_health` are modeled separately so a `DRAINING` node can accurately transition to `UNREACHABLE` or `OFFLINE` without contradictory state.

### `NodeHealth`
- **Purpose:** Latest health and capacity observation from polling.
- **Attributes:** `node_id`, `observed_at`, `last_healthy_at`, `physical_total_bytes`, `physical_free_bytes`, `managed_used_bytes`, `consecutive_failures`, `last_error`.

### `File` & `FileManifest`
- **Purpose:** Logical user-visible file and its ordered list of chunks.
- **Attributes (`File`):** `file_id`, `name` (validated UTF-8, no control chars or path traversal), `size_bytes`, `file_plaintext_digest` (BLAKE3 of full plaintext), `replication_factor`, `state` (`COMMITTED | DELETED`), `created_at`, `updated_at`, `deleted_at`.
- **Duplicate Filename Policy:** Multiple files may share a human-readable `name` or uniqueness may be enforced—**MVP Policy:** `file_id` is the authoritative primary key; `name` is unique among non-deleted files (`UNIQUE(name) WHERE state = 'COMMITTED'`), rejecting duplicate active names with `FILE_ALREADY_EXISTS` unless the user renames or deletes the existing file.
- **Attributes (`ManifestEntry`):** `file_id`, `chunk_index` (`0..N`), `chunk_id`, `chunk_generation_id`, `plaintext_offset`, `plaintext_length`.

### `Chunk` & `ChunkGeneration`
- **Purpose:** Separates logical content identity from immutable physical encrypted representations.
- **Attributes (`Chunk`):** `chunk_id`, `plaintext_digest` (UNIQUE), `plaintext_length`, `active_generation_id` (nullable while `CREATING`), `state` (`CREATING | ACTIVE | DELETING | RETIRED`), `created_at`.
- **Attributes (`ChunkGeneration`):** `generation_id`, `chunk_id`, `envelope_version`, `payload_digest`, `payload_length`, `state` (`CREATING | ACTIVE | DELETING | DELETED`), `created_at`, `marked_deleting_at`.

### `ChunkReplica`
- **Purpose:** Tracks placement of a specific `ChunkGeneration` on a specific `StorageNode`.
- **Identity:** Composite `(generation_id, node_id)`.
- **Attributes:** `generation_id`, `node_id`, `state` (`WRITING | CONFIRMED | SUSPECT | CORRUPTED | MISSING | DELETED`), `last_verified_at`, `created_at`, `updated_at`.

### `Upload`
- **Purpose:** Tracks an in-flight or completed upload session.
- **Attributes:** `upload_id`, `idempotency_key` (optional, UNIQUE when present), `target_file_name`, `expected_size_bytes` (optional), `replication_factor`, `state` (`PENDING | RECEIVING | REPLICATING | COMMITTING | COMMITTED | FAILED | ABORTED`), `committed_file_id`, `error_code`, `created_at`, `updated_at`.

### `CapacityReservation`
- **Purpose:** Prevents concurrent uploads/repairs from over-committing a node's quota.
- **Attributes:** `reservation_id`, `owner_kind` (`UPLOAD | REPAIR`), `owner_id`, `node_id`, `generation_id`, `reserved_bytes`, `state` (`RESERVED | IN_FLIGHT | CONFIRMED | UNCERTAIN | RELEASED`), `created_at`, `updated_at`.

### `RepairJob`
- **Purpose:** Persistent work item to restore under-replicated or corrupted chunks.
- **Attributes:** `job_id`, `generation_id`, `reason` (`UNDER_REPLICATED | CORRUPTED | NODE_DRAIN`), `state` (`PENDING | RUNNING | SUCCEEDED | FAILED | UNRECOVERABLE`), `attempt_count`, `next_retry_at`, `last_error`, `created_at`, `updated_at`.

### `OperationalEvent`
- **Purpose:** Bounded audit/activity log for CLI `events` and Web UI Activity view.
- **Attributes:** `event_id`, `category`, `severity` (`INFO | WARN | ERROR`), `entity_type`, `entity_id`, `message`, `created_at`.
