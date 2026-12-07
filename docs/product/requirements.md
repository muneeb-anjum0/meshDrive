# Product Requirements & MVP Scope

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Product Definition

MeshDrive is a self-hosted distributed storage engine that aggregates spare storage capacity across multiple independent machines into a single logical storage pool. Users interact with one unified system via a Rust CLI or a React/TypeScript Web UI, while MeshDrive handles content-addressed chunking, deduplication, authenticated encryption, replica placement, integrity verification, and failure repair.

---

## 2. User Scenarios

### Scenario A: Initial Setup
- **Preconditions:** Coordinator host and ≥1 (recommended ≥3 for RF=2) storage nodes are installed and reachable over a trusted private network or localhost/Docker network.
- **User Action:** Initialize coordinator (`meshdrive init`), start storage nodes with unique identities and configured quotas, enroll nodes (`meshdrive node add`), set desired replication factor (default `2`), and run `meshdrive status`.
- **Expected Behavior:** Coordinator validates node reachability and credentials, records node identities and quotas in SQLite, and reports cluster health (`HEALTHY`), total physical capacity, and eligible nodes.
- **Expected Failure Behavior:** Unreachable node or invalid node credential fails enrollment with a clear diagnostic error (`NODE_UNREACHABLE` / `NODE_AUTH_FAILED`) without registering a broken node as healthy.
- **Success Criteria:** `meshdrive status` and the Web UI Overview display all enrolled nodes as `HEALTHY` with accurate capacity.
- **Limitations:** No automatic peer discovery in MVP; node endpoints and credentials must be configured explicitly.

### Scenario B: Upload
- **Preconditions:** Cluster is `READY`; at least `RF` eligible `HEALTHY` nodes have sufficient allocatable capacity.
- **User Action:** Upload a file via `meshdrive upload <path>` or Web UI drag-and-drop.
- **Expected Behavior:** Coordinator streams the file in bounded fixed-size chunks (default 4 MiB), computes plaintext BLAKE3 digests, deduplicates or encrypts with XChaCha20-Poly1305, reserves capacity on distinct eligible nodes, writes encrypted payloads, verifies durable acknowledgements, and atomically commits the file manifest in SQLite.
- **Expected Failure Behavior:** If fewer than `RF` nodes are eligible, capacity is insufficient, or a node write fails without an eligible fallback, the upload fails (`INSUFFICIENT_REPLICAS` / `INSUFFICIENT_CAPACITY`), releases capacity reservations, and never exposes a partial file as committed.
- **Success Criteria:** Committed file appears in `files list` with `RF` confirmed replicas per chunk and a valid ordered manifest.
- **Limitations:** Throughput is bounded by the single coordinator's CPU and network bandwidth.

### Scenario C: Download
- **Preconditions:** File is in `COMMITTED` state; at least one valid replica exists on an accessible node for every chunk in the manifest.
- **User Action:** Request download via `meshdrive download <file-id> --output <path>` or Web UI.
- **Expected Behavior:** Coordinator resolves the ordered manifest, fetches encrypted chunks from healthy replicas, verifies encrypted payload digest, authenticates/decrypts via XChaCha20-Poly1305, verifies plaintext BLAKE3 digest, and streams bytes in exact order. CLI writes to a temporary file and atomically renames only after full verification.
- **Expected Failure Behavior:** If a replica is corrupt or unreachable, coordinator retries alternative replicas. If all replicas for any chunk fail or are inaccessible, the download fails honestly (`CHUNK_UNAVAILABLE` / `INTEGRITY_ERROR`) and never publishes corrupted or partial output as valid.
- **Success Criteria:** Reconstructed file's cryptographic hash matches the original uploaded file's hash.
- **Limitations:** Browser-native downloads cannot perform client-side atomic temp-file rename; interrupted streams must be detected via HTTP transfer completion/UI transfer status.

### Scenario D: Duplicate Content (Deduplication)
- **Preconditions:** A committed file already contains chunk `C` with an `ACTIVE` canonical generation.
- **User Action:** Upload a new file containing identical chunk `C`.
- **Expected Behavior:** Coordinator computes plaintext BLAKE3 digest, finds the `ACTIVE` canonical chunk, verifies that its existing replicas satisfy the new upload's required `RF` (replicating the existing encrypted payload to additional nodes if currently under-replicated), and references the canonical chunk in the new manifest without re-encrypting.
- **Expected Failure Behavior:** If the existing canonical chunk has zero valid surviving replicas, deduplication does not trust the stale row; a fresh generation is encrypted and stored.
- **Success Criteria:** Physical storage used does not double for identical chunks; both files remain independently downloadable and deletable.
- **Limitations:** Plaintext BLAKE3 hashes in coordinator SQLite reveal chunk-level equality across files within the cluster.

### Scenario E: Node Failure
- **Preconditions:** Cluster has 3 nodes with `RF=2`; files are committed across nodes.
- **User Action:** Terminate one storage node unexpectedly.
- **Expected Behavior:** Health manager marks the node `UNREACHABLE` and, after the configured grace period, `OFFLINE`. Affected chunks are flagged as under-replicated (`1/2`). Surviving files remain downloadable from the remaining valid replica. Repair engine schedules bounded background repair jobs to restore `RF=2` on eligible healthy nodes (if capacity and a 3rd node exist).
- **Expected Failure Behavior:** If a chunk loses *all* replicas, it is marked `UNRECOVERABLE` and reported honestly; repair does not loop infinitely.
- **Success Criteria:** Files remain readable during single-node loss; `RF=2` is restored automatically when an eligible destination node is available.
- **Limitations:** With only 2 nodes and `RF=2`, losing 1 node leaves no 2nd distinct node for repair until a replacement node is added.

### Scenario F: Corruption
- **Preconditions:** A stored encrypted chunk file on a node is modified externally (bit-rot or tampering).
- **User Action:** User downloads or runs `meshdrive verify <file-id>` (or background verification runs).
- **Expected Behavior:** Payload digest check or XChaCha20-Poly1305 authentication tag fails. Replica is marked `CORRUPTED` (never returned to user). Coordinator fetches from an alternative valid replica and schedules a repair job to replace the corrupted replica.
- **Expected Failure Behavior:** If no uncorrupted replica remains, the system reports `INTEGRITY_ERROR` / `UNRECOVERABLE` and refuses to serve the corrupted bytes.
- **Success Criteria:** Corrupted bytes are never silently returned; valid content is recovered from surviving replicas.
- **Limitations:** Background verification is periodic; silent corruption on disk is detected upon read or scheduled scrub.

### Scenario G: Coordinator Restart
- **Preconditions:** Coordinator has committed files and possibly an in-flight `UPLOADING` operation or `PENDING` repair jobs.
- **User Action:** Coordinator process terminates unexpectedly and restarts.
- **Expected Behavior:** Startup sequence acquires exclusive process lock, opens SQLite (WAL recovery), transitions interrupted `PENDING`/`RECEIVING`/`REPLICATING` uploads to `ABORTED`, releases their capacity reservations, resumes `PENDING` repair jobs, and exposes `/ready` only after reconciliation completes.
- **Expected Failure Behavior:** If SQLite metadata or the master encryption key is missing/corrupt, coordinator refuses to become ready and fails fast with a clear diagnostic.
- **Success Criteria:** All previously committed files remain intact and downloadable; interrupted uploads do not appear as committed.
- **Limitations:** Coordinator downtime temporarily halts all cluster reads and writes.

### Scenario H: Maintenance
- **Preconditions:** Cluster is running with stored files and nodes.
- **User Action:** Operator inspects storage accounting (`status`), drains a node (`meshdrive node drain <id>`), runs integrity verification (`verify`), or previews/runs garbage collection (`maintenance gc --dry-run`).
- **Expected Behavior:** Draining prevents new placements on the target node and schedules migration/repair of its chunks if healthy destinations exist. Dry-run GC lists eligible orphaned chunk generations past the retention grace period without deleting data.
- **Expected Failure Behavior:** Draining or retiring a node that holds the *only* surviving copy of a chunk without an eligible destination warns/blocks destructive retirement.
- **Success Criteria:** Operator has accurate visibility and safe, confirmed control over node lifecycle and reclamation.
- **Limitations:** In MVP, physical garbage collection is an explicit, conservative maintenance operation (disabled by default until verified safe).

---

## 3. MVP Scope & Explicit Non-Goals

### Included in MVP
- Single-administrator authenticated Coordinator (Axum + SQLite) + independent Storage Nodes + Rust CLI + React/TypeScript Web UI.
- Fixed-size (4 MiB default) streaming chunking, BLAKE3 plaintext hashing, XChaCha20-Poly1305 chunk encryption, deduplication, and `RF=2` (configurable `RF=1` for single-node dev) replication.
- Health polling, node draining, bounded background repair, logical deletion, conservative GC preview/execution, structured logging, and Docker Compose 3-node dev cluster.

### Explicitly Excluded from MVP (Future Roadmap)
- Distributed consensus (Raft/Paxos) or multiple active coordinators.
- FUSE/POSIX filesystem mounts, automatic folder sync, or collaborative editing.
- Erasure coding, content-defined chunking (CDC), file version history, or encryption key rotation.
- Public sharing links, multi-tenancy, enterprise RBAC, mobile apps, Kubernetes, blockchain, or AI features.
- Automatic disk formatting/partitioning or deleting user source files after upload.
