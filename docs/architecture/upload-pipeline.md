# Upload Pipeline & Concurrent Deduplication

## Phase 8 implementation

The [client](client.md) hashes before streaming and checks the committed response. It never selects nodes or retries a lost acknowledgment.

## Phase 7 implementation

Foreground extension shares the generation lock and debit ledger with repair. Only active owners count at manifest commit. See [recovery](../architecture/recovery-repair.md).

Secure writes seal a new generation once. Extension authenticates and copies the existing bytes. See [secure operation](../security/secure-cluster.md).

New generations require WRITING before PUT and CONFIRMED before activation. Deduplicated generations require remote verification. Extension requires at least one verified source and matching incoming plaintext. A failed node request cannot select a local fallback.

```mermaid
sequenceDiagram
    Client->>Coordinator: Stream file with optional RF
    loop Each chunk
        Coordinator->>SQLite: Resolve digest or claim generation
        opt New generation
            Coordinator->>Coordinator: Seal once with fresh nonce
        end
        opt Active generation
            Coordinator->>Nodes: GET recorded copies until sufficient
            Coordinator->>SQLite: Record checks after AEAD and content verification
        end
        opt Additional copies needed
            Coordinator->>SQLite: Reserve distinct destinations atomically
            Coordinator->>Nodes: Parallel PUT of identical envelope
            Nodes-->>Coordinator: Receipt or verification after ambiguity
            Coordinator->>SQLite: Fence outcomes and activate new generation
        end
    end
    Coordinator->>SQLite: Recheck evidence and commit manifest together
    Coordinator-->>Client: File ID after commit
```

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Future design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Upload Sequence

```mermaid
sequenceDiagram
    autonumber
    actor Client as CLI / Web UI
    participant Coord as Coordinator API & Orchestrator
    participant DB as SQLite Metadata
    participant Node1 as Storage Node A
    participant Node2 as Storage Node B

    Client->>Coord: POST /api/v1/files (Idempotency-Key, stream)
    Coord->>DB: Check Idempotency-Key & active filename uniqueness
    Coord->>DB: Insert upload (state=RECEIVING)
    loop For each <=4 MiB chunk (bounded concurrency)
        Coord->>Coord: Read chunk + compute PlaintextDigest (BLAKE3)
        Coord->>DB: Claim or lookup canonical chunk (CREATING vs ACTIVE)
        alt Chunk is ACTIVE with >= RF valid replicas
            Coord->>DB: Pin generation in upload_chunks
        else Chunk is ACTIVE but under-replicated (< RF)
            Coord->>Node1: Fetch existing encrypted envelope
            Coord->>DB: Reserve capacity on additional node(s)
            Coord->>Node2: PUT /internal/v1/chunks/{gen_id}
            Coord->>DB: Confirm replica + pin in upload_chunks
        else New chunk (claimed CREATING)
            Coord->>Coord: Encrypt with XChaCha20-Poly1305 + PayloadDigest
            Coord->>DB: Insert chunk_generation + capacity_reservations (RESERVED)
            par Write RF replicas
                Coord->>Node1: PUT /internal/v1/chunks/{gen_id}
            and
                Coord->>Node2: PUT /internal/v1/chunks/{gen_id}
            end
            Coord->>DB: Confirm replicas + promote chunk/gen to ACTIVE + pin upload_chunks
        end
    end
    Coord->>DB: Validate all chunks >= RF & unique nodes -> Commit file + upload=COMMITTED
    Coord-->>Client: 201 Created (FileMetadata)
```

---

## 2. Upload Lifecycle State Machine

```mermaid
stateDiagram-v2
    [*] --> PENDING
    PENDING --> RECEIVING : Stream started
    RECEIVING --> REPLICATING : Final chunk hashed
    REPLICATING --> COMMITTING : All chunks >= RF confirmed
    COMMITTING --> COMMITTED : Atomic DB commit
    PENDING --> FAILED : Validation/Quota error
    RECEIVING --> FAILED : Stream/Node/RF error
    REPLICATING --> FAILED : Node/RF error
    PENDING --> ABORTED : Client cancel / Restart recovery
    RECEIVING --> ABORTED : Client disconnect / Restart recovery
    REPLICATING --> ABORTED : Restart recovery
```

- **Terminal States:** `COMMITTED`, `FAILED`, `ABORTED`.
- **Ownership:** Only the owning upload task (or startup reconciler on crash) mutates an upload's state.

---

## 3. Concurrent Deduplication Protocol

When Upload A and Upload B encounter the same `PlaintextDigest` simultaneously:

1. **Persisted Creation Claim in SQLite:** Inside a short transaction, each upload attempts to claim an unknown chunk by inserting `chunks` with `state = 'CREATING'`, `claim_upload_id`, `claim_attempt_id` (UUIDv4), `expected_generation_id` (UUIDv4), and `claim_expires_at`, alongside a `CREATING` row in `chunk_generations` (`payload_digest = NULL`, `payload_length = NULL`).
2. **Winner (Creator):** The upload whose `claim_attempt_id` matches the persisted claim owns encrypting the chunk, writing `RF` replicas, and executing a **conditional transition**:
   `UPDATE chunks SET state='ACTIVE', active_generation_id=? ... WHERE chunk_id=? AND state='CREATING' AND claim_attempt_id=? AND expected_generation_id=?`
   A stale or timed-out creator whose claim was replaced **cannot** publish a canonical generation.
3. **Follower (Lost-Wakeup-Safe Coalescing):** If Upload B sees `state = 'CREATING'`, it registers a `tokio::sync::Notify` listener **before** re-checking SQLite (preventing missed notifications), then awaits notification or bounded poll timeout.
4. **Expired / Interrupted Claims:** If `claim_expires_at` passes or the coordinator restarts, a new uploader (or startup reconciler) atomically replaces the stale `claim_attempt_id` and `expected_generation_id` in SQLite.
5. **Ignoring Reclaiming Chunks:** If `chunks.state` is `DELETING` or `RETIRED`, deduplication **never** reuses it; a new `ChunkGenerationId` is created.

---

## 4. Failure Scenarios

| Scenario | Behavior |
|---|---|
| **Client disconnects mid-stream** | Coordinator cancels chunk tasks, marks upload `ABORTED`, releases `RESERVED` capacity. Remote writes already in flight are marked `UNCERTAIN` and reconciled. |
| **Remote write succeeds, ack lost (timeout)** | Reservation transitions to `UNCERTAIN`. Coordinator may issue `HEAD /internal/v1/chunks/{gen_id}` (checking `PayloadDigest`). If present and valid, transitions to `CONFIRMED`. |
| **Coordinator crashes after remote writes, before DB commit** | Startup reconciler marks upload `ABORTED`, releases reservations. Unreferenced physical chunks remain safely on nodes until conservative GC. |
| **Coordinator commits file, crashes before HTTP response** | Client retries with the same `Idempotency-Key`. Coordinator finds `uploads.state = 'COMMITTED'` and returns the committed `FileMetadata` without re-uploading. |
| **Insufficient eligible nodes / storage** | Upload fails immediately with `INSUFFICIENT_REPLICAS` or `INSUFFICIENT_CAPACITY` before committing; never lowers RF silently. |
| **Empty file (0 bytes)** | Validated and committed immediately with `size_bytes = 0`, 0 `file_chunks` rows, and BLAKE3("") as `file_plaintext_digest`. |
| **File exceeds configured limits** | Rejected at HTTP body limit or chunk loop boundary with `PAYLOAD_TOO_LARGE` (`413`). |
| **Long-running upload** | Per-chunk HTTP timeouts (bounded) apply to node writes, while overall upload stream uses an idle-read timeout rather than a short total wall-clock cap. |
