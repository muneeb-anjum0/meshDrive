# Upload Pipeline & Concurrent Deduplication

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

1. **Atomic Claim in SQLite:** Inside a short transaction, each upload executes `INSERT INTO chunks (chunk_id, plaintext_digest, ..., state) VALUES (?, ?, ..., 'CREATING') ON CONFLICT(plaintext_digest) DO NOTHING`, then reads the `chunks` row.
2. **Winner (Creator):** The upload whose `chunk_id` matches (or that inserted `CREATING`) owns creating the `ChunkGeneration`, encrypting once, writing `RF` replicas, and updating `chunks.state = 'ACTIVE'` with `active_generation_id`.
3. **Follower (Coalescing):** If Upload B sees `state = 'CREATING'`, it waits on an in-process `tokio::sync::Notify` keyed by `PlaintextDigest` (with a bounded timeout) until Upload A promotes the chunk to `ACTIVE` or marks it `FAILED`/deletes the stale claim. If Upload A fails or crashes, the stale `CREATING` claim is cleared and Upload B retries the claim.
4. **Ignoring Reclaiming Chunks:** If `chunks.state` is `DELETING` or `RETIRED`, deduplication **never** reuses it; a new `ChunkGeneration` is created (see [Recovery & Safe GC](recovery-repair.md)).
5. **Process Crash Safety:** Because `CREATING` is persisted in SQLite, if the coordinator crashes mid-creation, startup reconciliation removes unreferenced `CREATING` claims and aborts interrupted uploads.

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
