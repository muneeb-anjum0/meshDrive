# Node Lifecycle, Repair Engine & Safe Garbage Collection

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Node Lifecycle (Two-Axis Model)

Operational intent and observed health are tracked independently:

- **Operational Intent:** `ACTIVE` → `DRAINING` → `RETIRED`
- **Observed Health:** `REGISTERED` → `HEALTHY` ↔ `UNREACHABLE` → `OFFLINE` (and `OFFLINE` → `HEALTHY` on recovery)

```mermaid
stateDiagram-v2
    [*] --> REGISTERED
    REGISTERED --> HEALTHY : First health check OK
    HEALTHY --> UNREACHABLE : Consecutive failures >= 1
    UNREACHABLE --> HEALTHY : Health check OK
    UNREACHABLE --> OFFLINE : Failure duration > health_grace_secs
    OFFLINE --> HEALTHY : Health check OK
```

- `DRAINING` nodes are excluded from new placements immediately; repair jobs migrate their replicas to `ACTIVE` + `HEALTHY` nodes.
- `RETIRED` requires explicit admin confirmation and fails if the node holds the sole surviving replica of any committed chunk.

---

## 2. Repair Engine

- **Bounded Subsystem:** Runs inside the coordinator with configurable `max_concurrent_repairs` (default `2`) and `repair_bandwidth_limit` so foreground uploads/downloads are never starved.
- **Triggers:** Node transitions to `OFFLINE`, node marked `DRAINING`, or replica marked `CORRUPTED`/`MISSING` during read/scrub.
- **Job Deduplication:** `UNIQUE(generation_id) WHERE state IN ('PENDING', 'RUNNING')` in `repair_jobs`.
- **Returning Offline Node:** If a node returns `HEALTHY` after replacement replicas were created, chunks are over-replicated (`3/2`). Extra replicas are **preserved** until an explicit, safe reclamation policy runs.

```mermaid
stateDiagram-v2
    [*] --> PENDING
    PENDING --> RUNNING : Worker picks job
    RUNNING --> SUCCEEDED : Replicas >= RF
    RUNNING --> PENDING : Transient failure (backoff, attempts < max)
    RUNNING --> FAILED : Max retries exhausted
    RUNNING --> UNRECOVERABLE : 0 valid source replicas exist
```

```mermaid
sequenceDiagram
    participant Sched as Repair Scheduler
    participant DB as SQLite
    participant Src as Source Node
    participant Dst as Destination Node

    Sched->>DB: Claim PENDING RepairJob (state=RUNNING)
    Sched->>DB: Select CONFIRMED replica on HEALTHY Src + eligible Dst
    Sched->>DB: Insert CapacityReservation (RESERVED)
    Sched->>Src: GET /internal/v1/chunks/{gen_id}
    Sched->>Sched: Verify PayloadDigest
    Sched->>Dst: PUT /internal/v1/chunks/{gen_id}
    Sched->>DB: Confirm replica + Reservation=CONFIRMED + Job=SUCCEEDED
```

---

## 3. Generation-Aware Safe Garbage Collection (GC)

`ChunkGenerationId` UUIDs prevent stale `DELETE` requests from deleting a *newly* uploaded generation, **but do not alone protect** against all concurrency races. Physical GC must enforce all of the following guards:
- **Committed & Pending Uploads:** Zero rows in `file_chunks` (for `COMMITTED` files) and zero rows in `upload_chunks` (for active uploads).
- **Active Downloads, Verifications & Repairs:** Zero in-memory download/verify pins and zero `PENDING`/`RUNNING` `repair_jobs` referencing the `generation_id`.
- **Delayed Writes:** Storage nodes record a bounded tombstone upon `DELETE` so any delayed `PUT` for that deleted `generation_id` is rejected (`409 Conflict`).
- **Restored Older Metadata & Interrupted Reclamation:** Generations marked `DELETING` remain quarantined across coordinator restarts and are never resurrected.
- **MVP Policy:** Physical GC is **disabled by default** in MVP. Logical deletion (`files.state = 'DELETED'`) is standard; manual physical reclamation (`maintenance gc --dry-run` / `--execute`) is permitted only after Phase 11 race-condition tests verify safety (unreclaimed deleted storage is otherwise an intentional MVP limitation).

```mermaid
stateDiagram-v2
    [*] --> CREATING
    CREATING --> ACTIVE : >= RF replicas confirmed
    ACTIVE --> DELETING : 0 committed/pending/download refs + grace elapsed
    DELETING --> DELETED : All replicas deleted on nodes
```

### Safe Normal Reclamation
```mermaid
sequenceDiagram
    participant GC as Maintenance GC
    participant DB as SQLite
    participant Node as Storage Node

    GC->>DB: Tx: Check 0 file_chunks, 0 upload_chunks, not pinned, past grace
    GC->>DB: Tx: Set generation.state = DELETING
    GC->>Node: DELETE /internal/v1/chunks/{gen_id}
    Node-->>GC: 200 OK (or 404 idempotent)
    GC->>DB: Tx: Set replica=DELETED, generation.state=DELETED
```

### Concurrent Re-Upload While Older Generation Is Being Reclaimed
```mermaid
sequenceDiagram
    participant GC as Maintenance GC
    participant DB as SQLite
    participant Upload as New Upload
    participant Node as Storage Node

    GC->>DB: Tx: Mark Gen-1 state = DELETING
    Upload->>DB: Tx: Lookup PlaintextDigest -> sees Gen-1 is DELETING
    Upload->>DB: Tx: Create new Gen-2 (UUIDv4) state = CREATING
    Upload->>Node: PUT /internal/v1/chunks/{Gen-2}
    GC->>Node: Delayed DELETE /internal/v1/chunks/{Gen-1}
    Note over Node: Deleting Gen-1 leaves Gen-2 intact because their UUIDs differ
```

---

## 4. Coordinator Singleton & Backup/Restore

- **Singleton Lock:** On startup, coordinator acquires an exclusive advisory `flock` on `<state_dir>/coordinator.lock`. A second instance exits immediately with `LOCK_HELD`.
- **Startup Sequence:** Validate config → Acquire `flock` → Open SQLite (WAL) & run migrations → Load master key → Reconcile `PENDING/RECEIVING/REPLICATING` uploads to `ABORTED` → Transition `RESERVED/IN_FLIGHT` reservations to `UNCERTAIN`/reconcile → Start health poller & repair worker → Mark `/ready` `200 OK`.
- **Backup & Restore:** Back up SQLite via `sqlite3 .backup` + encrypted/offline backup of `master.key`. If an older DB backup is restored, recently committed files after the backup timestamp are lost (documented RPO), and any DB-referenced generations already reclaimed on nodes are honestly reported `UNRECOVERABLE`.
