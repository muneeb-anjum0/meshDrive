# Consistency, Durability & Availability Model

## Phase 7 implementation

Recovery retains uncertain writes across cancellation and only adopts an active placement after durable verification and a matching authenticated GET. Incomplete repair claims retry on startup. See [recovery](../architecture/recovery-repair.md).

Encryption precedes remote publication. Retries reuse the canonical bytes. An uncertain ciphertext write remains charged even after cancellation. See [secure operation](../security/secure-cluster.md).

Node publication and SQL commit are separate durability boundaries. A crash between them can leave an orphan. Startup marks outstanding writes uncertain and retires unfinished generation claims.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Consistency Boundaries

- **Metadata Consistency (Strong, Single-Node ACID):** All manifest commits, chunk claims, capacity reservations, and node state transitions are serialized by SQLite in WAL mode on the coordinator.
- **Remote Storage Consistency (Non-Atomic Bridge):** Remote HTTP writes to storage nodes cannot participate in SQLite transactions. MeshDrive bridges this using **pre-write state (`CREATING`, `RESERVED`)**, **idempotent node writes**, and **post-crash reconciliation (`UNCERTAIN` → `HEAD` check)**.

---

## 2. Upload Lifecycle Milestones

MeshDrive distinguishes six distinct upload events:
1. **Request Accepted:** HTTP auth and headers validated.
2. **Bytes Received:** Client stream chunk read into coordinator memory.
3. **Chunk Persisted:** Storage node wrote `.mchk` temp file, called `sync_all()`, and atomically renamed.
4. **Replica Verified:** Coordinator received `200/201` from `RF` distinct nodes confirming `PayloadDigest`.
5. **File Committed:** Coordinator committed `files`, `file_chunks`, and `uploads.state = 'COMMITTED'` in SQLite.
6. **Response Delivered:** `201 Created` received by client (idempotent retries via `Idempotency-Key` recover from dropped responses).

---

## 3. Availability & Failure Guarantees

| Failure Scenario | MVP Guarantee | Explicit Limitation |
|---|---|---|
| **Storage-node process crash** | Surviving files with ≥1 valid replica remain readable; upload fails cleanly if `< RF` nodes remain. | Reads fail for chunks whose *only* surviving replicas are on the crashed node. |
| **Storage-node OS restart** | Committed `.mchk` files survive via `sync_all()`; node rejoins `HEALTHY` automatically. | Assumes local POSIX filesystem honours `fsync`. |
| **Coordinator process crash** | Committed manifests survive; in-flight uploads abort cleanly on restart. | Cluster unavailable during coordinator downtime. |
| **Network interruption** | Bounded timeouts + retries; `UNCERTAIN` reservations reconciled. | Flapping nodes wait for `health_grace_secs` before repair. |
| **Corrupted replica** | Detected on read/verify via `PayloadDigest` + AEAD + `PlaintextDigest`; fallback to valid replica. | Silent bit-rot on idle chunks is detected only on read or scheduled scrub. |
| **Physical disk / host failure** | Tolerated if `RF >= 2` and replicas reside on **separate physical hosts/disks**. | **3 Docker containers on 1 host disk do NOT protect against disk/host failure.** |
| **Metadata DB or Master Key loss** | **Not recoverable in MVP** without external backups. | Encrypted chunks on nodes cannot be mapped or decrypted without DB + key. |
