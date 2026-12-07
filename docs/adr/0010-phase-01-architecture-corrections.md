# ADR-0010: Phase 1 Architectural Corrections

- **Status:** Accepted
- **Context:** An independent review of Phase 0 specifications identified concurrency, relational-integrity, credential-ownership, capacity-accounting, and SQLite durability gaps that must be resolved before Phase 2+ implementation.
- **Decision:**
  1. **Atomic No-Replace Publication:** Replace check-then-rename with `std::fs::hard_link` + temp unlink + directory `sync_all()` (safe Rust, atomic `EEXIST`).
  2. **Strict Identifier Separation:** `FileId`, `UploadId`, `NodeId`, `ChunkId`, `ChunkGenerationId` are distinct `UUIDv4` newtypes; `PlaintextDigest` and `PayloadDigest` are distinct 32-byte BLAKE3 newtypes.
  3. **Persisted Dedup Claims:** `chunks` persists `claim_upload_id`, `claim_attempt_id`, `expected_generation_id`, and `claim_expires_at`; transitions validate ownership atomically, and waiters register `Notify` before re-checking SQLite.
  4. **Composite Relational Integrity:** `chunk_generations` adds `UNIQUE(chunk_id, generation_id)` referenced by composite FKs from `file_chunks`, `upload_chunks`, and `chunks.active_generation_id`; `payload_digest`/`payload_length` are nullable while `CREATING` and checked non-null when `ACTIVE`.
  5. **Node Credential Ownership:** Coordinator stores outbound 256-bit node tokens securely (`0600`); storage nodes store SHA-256 verifiers and compare in constant time.
  6. **Reservation Absorption:** `CONFIRMED` reservations remain held until a fresher `node_health` observation absorbs them; `UNCERTAIN` reservations expire conservatively; all math uses checked/saturating arithmetic.
  7. **Conservative GC:** Physical GC is disabled by default until Phase 11 race-condition tests pass.
  8. **SQLite Durability:** Default to `PRAGMA synchronous = FULL;` in WAL mode.
- **Consequences:** Slightly higher SQLite commit latency (`FULL`) and stricter schema constraints, in exchange for eliminating TOCTOU races and metadata drift.
- **Reconsideration:** Re-evaluate `synchronous = FULL` or GC automation only after Phase 11/12 verification and benchmarks.
