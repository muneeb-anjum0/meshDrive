# Metadata Database Design (SQLite)

## Phase 7 implementation

Migration 0006 adds repair_jobs, repair_attempts, recovery_policy, scrub_progress, drains, the protection view and an outage timestamp. Internal owners share the existing reservation ledger. The client transfer list excludes them. See [recovery](../architecture/recovery-repair.md).

Migration 0005 retains the constrained old columns as legacy_format. Authoritative payload_format on cluster and generations must match. The secure cluster stores a BLAKE3 key_id and rejects a different key at startup. See [secure operation](../security/secure-cluster.md).

Migration 0002 persists cluster_settings.storage_mode, storage_nodes, node_health and chunk_replicas. Placement rows reference generation and node IDs. Existing databases stay local.

Migration 0004 supersedes the single-owner index from 0003. It preserves the pair key and adds upload evidence, reservation attempts, capacity epochs and per-file RF. The old constrained column survives as a compatibility marker. A trigger on file_chunks rejects a remote insert unless the active generation, plaintext length and required number of distinct verified receipts agree. Local databases bypass the remote receipt trigger. No migration rewrites legacy file contents.

```mermaid
erDiagram
    CHUNK_GENERATIONS ||--o{ REPAIR_JOBS : protects
    REPAIR_JOBS ||--o{ REPAIR_ATTEMPTS : owns
    UPLOADS ||--o| REPAIR_ATTEMPTS : fences
    STORAGE_NODES ||--|| NODE_HEALTH : has
    STORAGE_NODES ||--o{ CHUNK_REPLICAS : owns
    CHUNKS ||--o{ CHUNK_GENERATIONS : versions
    CHUNK_GENERATIONS ||--o{ CHUNK_REPLICAS : locates
    CHUNK_REPLICAS ||--o{ CAPACITY_RESERVATIONS : charges
    UPLOADS ||--o{ CAPACITY_RESERVATIONS : owns
    UPLOADS ||--o{ UPLOAD_EVIDENCE : collects
    CHUNK_REPLICAS ||--o{ UPLOAD_EVIDENCE : supports
    UPLOADS ||--o{ UPLOAD_CHUNKS : stages
    CHUNK_GENERATIONS ||--o{ UPLOAD_CHUNKS : references
    FILES ||--o{ FILE_CHUNKS : orders
    CHUNK_GENERATIONS ||--o{ FILE_CHUNKS : supplies
```

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Entity Relationship Diagram

```mermaid
erDiagram
    STORAGE_NODES ||--o| NODE_HEALTH : reports
    STORAGE_NODES ||--o{ CHUNK_REPLICAS : stores
    STORAGE_NODES ||--o{ CAPACITY_RESERVATIONS : allocates

    FILES ||--o{ FILE_CHUNKS : contains
    CHUNKS ||--o{ FILE_CHUNKS : referenced_by
    CHUNKS ||--o{ CHUNK_GENERATIONS : represented_by
    CHUNK_GENERATIONS ||--o{ CHUNK_REPLICAS : stored_as
    CHUNK_GENERATIONS ||--o{ REPAIR_JOBS : repaired_by
    CHUNK_GENERATIONS ||--o{ CAPACITY_RESERVATIONS : reserves

    UPLOADS ||--o| FILES : commits_to
    UPLOADS ||--o{ UPLOAD_CHUNKS : stages
    CHUNKS ||--o{ UPLOAD_CHUNKS : pinned_by
```

---

## 2. Table Specifications

### `cluster_settings`
- **PK:** `id` (`INTEGER CHECK (id = 1)` — singleton row)
- **Columns:** `cluster_id TEXT NOT NULL`, `default_rf INTEGER NOT NULL`, `chunk_size_bytes INTEGER NOT NULL`, `health_grace_secs INTEGER NOT NULL`, `gc_retention_secs INTEGER NOT NULL`, `updated_at TEXT NOT NULL`.

### `storage_nodes` *(original design, see migration 0002 for actual columns)*
- **PK:** `node_id TEXT PRIMARY KEY`
- **Unique:** `UNIQUE(name)`, `UNIQUE(endpoint_url)`
- **Columns:** `name TEXT NOT NULL`, `endpoint_url TEXT NOT NULL`, `outbound_credential_ref TEXT NOT NULL` (coordinator-side outbound credential reference; node stores its own SHA-256 verifier), `failure_domain TEXT`, `configured_quota_bytes INTEGER NOT NULL`, `operational_intent TEXT NOT NULL`, `observed_health TEXT NOT NULL`, `protocol_version INTEGER NOT NULL`, `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`.
- **Indexes:** `idx_nodes_eligibility (operational_intent, observed_health)`.

### `node_health`
- **PK/FK:** `node_id TEXT PRIMARY KEY REFERENCES storage_nodes(node_id) ON DELETE CASCADE`
- **Columns:** `observed_at TEXT NOT NULL`, `last_healthy_at TEXT`, `physical_total_bytes INTEGER NOT NULL`, `physical_free_bytes INTEGER NOT NULL`, `managed_used_bytes INTEGER NOT NULL`, `consecutive_failures INTEGER NOT NULL DEFAULT 0`, `last_error TEXT`.

### `files`
- **PK:** `file_id TEXT PRIMARY KEY`
- **Unique:** Partial unique index `CREATE UNIQUE INDEX uq_files_active_name ON files(name) WHERE state = 'COMMITTED'`
- **Columns:** `name TEXT NOT NULL`, `size_bytes INTEGER NOT NULL`, `file_plaintext_digest TEXT NOT NULL`, `replication_factor INTEGER NOT NULL`, `state TEXT NOT NULL` (`COMMITTED | DELETED`), `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`, `deleted_at TEXT`.

### `uploads`
- **PK:** `upload_id TEXT PRIMARY KEY`
- **Unique:** Partial unique index `CREATE UNIQUE INDEX uq_uploads_idempotency ON uploads(idempotency_key) WHERE idempotency_key IS NOT NULL`
- **FK:** `committed_file_id TEXT REFERENCES files(file_id)`
- **Columns:** `idempotency_key TEXT`, `target_file_name TEXT NOT NULL`, `expected_size_bytes INTEGER`, `replication_factor INTEGER NOT NULL`, `state TEXT NOT NULL`, `error_code TEXT`, `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`.

### `chunks`
- **PK:** `chunk_id TEXT PRIMARY KEY` (UUIDv4)
- **Unique:** `UNIQUE(plaintext_digest)`
- **Columns:** `plaintext_digest TEXT NOT NULL`, `plaintext_length INTEGER NOT NULL`, `active_generation_id TEXT`, `claim_upload_id TEXT`, `claim_attempt_id TEXT`, `expected_generation_id TEXT`, `claim_expires_at TEXT`, `state TEXT NOT NULL` (`CREATING | ACTIVE | DELETING | RETIRED`), `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`.
- **Relational Integrity:** `FOREIGN KEY (chunk_id, active_generation_id) REFERENCES chunk_generations(chunk_id, generation_id)` ensures an active generation always belongs to its declared logical chunk.

### `chunk_generations`
- **PK:** `generation_id TEXT PRIMARY KEY` (UUIDv4)
- **Unique:** `UNIQUE(chunk_id, generation_id)` (enables composite FK enforcement from manifests and `chunks`)
- **FK:** `chunk_id TEXT NOT NULL REFERENCES chunks(chunk_id)`
- **Columns:** `envelope_version INTEGER NOT NULL`, `payload_digest TEXT` (nullable while `CREATING`), `payload_length INTEGER` (nullable while `CREATING`), `state TEXT NOT NULL` (`CREATING | ACTIVE | DELETING | DELETED`), `created_at TEXT NOT NULL`, `marked_deleting_at TEXT`.
- **Check:** `CHECK (state != 'ACTIVE' OR (payload_digest IS NOT NULL AND payload_length IS NOT NULL))` — prevents impossible non-null requirements during `CREATING` while guaranteeing completeness once `ACTIVE`.
- **Indexes:** `idx_gen_chunk (chunk_id, state)`.

### `file_chunks` (Ordered Manifest)
- **PK:** `PRIMARY KEY (file_id, chunk_index)`
- **FKs:** `file_id TEXT NOT NULL REFERENCES files(file_id)`, `FOREIGN KEY (chunk_id, generation_id) REFERENCES chunk_generations(chunk_id, generation_id)` (prevents a manifest from pairing a logical chunk with an unrelated physical generation).
- **Columns:** `chunk_id TEXT NOT NULL`, `generation_id TEXT NOT NULL`, `plaintext_offset INTEGER NOT NULL`, `plaintext_length INTEGER NOT NULL`.
- **Notes:** Repeated identical chunks in one file have distinct `chunk_index` values and are fully supported.
- **Indexes:** `idx_file_chunks_gen (generation_id)`.

### `upload_chunks` (Staging / Pinning)
- **PK:** `PRIMARY KEY (upload_id, chunk_index)`
- **FKs:** `upload_id TEXT NOT NULL REFERENCES uploads(upload_id) ON DELETE CASCADE`, `FOREIGN KEY (chunk_id, generation_id) REFERENCES chunk_generations(chunk_id, generation_id)`.
- **Columns:** `chunk_id TEXT NOT NULL`, `generation_id TEXT NOT NULL`.
- **Notes:** Pins referenced generations while an upload is in progress so GC cannot touch them.

### `chunk_replicas`
- **PK:** `PRIMARY KEY (generation_id, node_id)`
- **FKs:** `generation_id TEXT NOT NULL REFERENCES chunk_generations(generation_id)`, `node_id TEXT NOT NULL REFERENCES storage_nodes(node_id)`
- **Columns:** `state TEXT NOT NULL` (`WRITING | CONFIRMED | SUSPECT | CORRUPTED | MISSING | DELETED`), `last_verified_at TEXT`, `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`.
- **Indexes:** `idx_replicas_node (node_id, state)`.

### `capacity_reservations`
- **PK:** `reservation_id TEXT PRIMARY KEY`
- **FKs:** `node_id TEXT NOT NULL REFERENCES storage_nodes(node_id)`, `generation_id TEXT NOT NULL REFERENCES chunk_generations(generation_id)`
- **Columns:** `owner_kind TEXT NOT NULL`, `owner_id TEXT NOT NULL`, `reserved_bytes INTEGER NOT NULL`, `state TEXT NOT NULL` (`RESERVED | IN_FLIGHT | CONFIRMED | UNCERTAIN | RELEASED`), `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`.
- **Indexes:** `idx_res_node_active (node_id, state)`.

### `repair_jobs`
- **PK:** `job_id TEXT PRIMARY KEY`
- **FK:** `generation_id TEXT NOT NULL REFERENCES chunk_generations(generation_id)`
- **Unique:** Partial unique index `CREATE UNIQUE INDEX uq_repair_active_gen ON repair_jobs(generation_id) WHERE state IN ('PENDING', 'RUNNING')` (prevents duplicate repair jobs).
- **Columns:** `reason TEXT NOT NULL`, `state TEXT NOT NULL`, `attempt_count INTEGER NOT NULL DEFAULT 0`, `next_retry_at TEXT NOT NULL`, `last_error TEXT`, `created_at TEXT NOT NULL`, `updated_at TEXT NOT NULL`.

### `events` & `schema_migrations`
- `events`: `event_id INTEGER PRIMARY KEY AUTOINCREMENT`, `category TEXT`, `severity TEXT`, `entity_type TEXT`, `entity_id TEXT`, `message TEXT`, `created_at TEXT`. Bounded via periodic pruning of old `INFO` events.
- `schema_migrations`: Managed by SQLx migrations.

---

## 3. Reference Counting & Authoritative Truth

MeshDrive **does not rely on manually incremented/decremented reference counters** for correctness. The authoritative reference set for any `generation_id` is computed directly inside a SQLite transaction from:
1. `file_chunks` joined to `files` where `files.state = 'COMMITTED'`
2. `upload_chunks` joined to `uploads` where `uploads.state IN ('PENDING', 'RECEIVING', 'REPLICATING', 'COMMITTING')`
3. In-memory active download pin table (protected by coordinator process lifetime)

---

## 4. SQLite Operational Configuration & Transaction Boundaries

- **Journal Mode:** `PRAGMA journal_mode = WAL;`
- **Synchronous (Durable Default):** `PRAGMA synchronous = FULL;` in WAL mode so committed manifests and claims are synced across transactions (accepting higher commit fsync latency for stronger power-loss durability). A development/benchmark `NORMAL` profile may be configured explicitly, but is never the production default. No SQLite setting protects against all hardware or filesystem failures.
- **Foreign Keys:** `PRAGMA foreign_keys = ON;` on every connection.
- **Busy Handling:** `PRAGMA busy_timeout = 5000;` + single-writer or small pool (e.g., 1 writer / bounded readers) to minimize `SQLITE_BUSY`.
- **Transaction Boundary Rule:** **Never hold a SQLite write transaction open across an HTTP call to a storage node.** Every remote operation uses a `claim/reserve -> release DB lock -> HTTP I/O -> update state` pattern.
- **Volume Requirement:** SQLite DB + WAL/SHM files must reside on a local POSIX filesystem, never on NFS/SMB.
- **Consistent Backup:** Use `sqlite3 <db> ".backup '<dest>'"` (SQLite Online Backup API), never raw `cp` while the coordinator is running.
