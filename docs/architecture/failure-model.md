# Failure Model & Matrix

## Phase 7 implementation

Structural shortage and observed damage can trigger immediate evaluation. Ordinary outages require continuous grace. A blocked job with no verified source never fabricates bytes. See [recovery](../architecture/recovery-repair.md).

Invalid keys stop secure startup. TLS failure never retries over HTTP. Envelope authentication failures produce AEAD_FAILED observations. See [secure operation](../security/secure-cluster.md).

Lost acknowledgments trigger same-generation verification. Unresolved placements remain uncertain. A single unavailable owner can prevent retrieval at RF1. At RF2 the other copy can serve a complete verified chunk.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Design Expectations (Untested until respective implementation phases).

| ID | Failure Scenario | Expected Behavior | Data Safety | Recovery Mechanism | Test Phase |
|---|---|---|---|---|---|
| **F-01** | Client disconnects mid-upload | Cancel chunk tasks; upload → `ABORTED`; release `RESERVED` capacity | No partial file exposed | Startup/abort reconciliation; GC cleans orphans | Phase 3, 11 |
| **F-02** | Duplicate upload request (`Idempotency-Key`) | Return existing `COMMITTED` file metadata or `409` if in progress | No duplicate file created | `uq_uploads_idempotency` constraint | Phase 3, 5 |
| **F-03** | Storage-node HTTP timeout | Reservation → `UNCERTAIN`; try alternative node if available | Chunk not assumed lost | Authenticated verification can resolve a lost receipt before final uncertainty | Phase 4, 5 |
| **F-04** | Lost write acknowledgement | Same as F-03; retry `PUT` is idempotent for same `PayloadDigest` | No duplicate/corrupt chunk | Idempotent node `PUT` and matching verification | Phase 4, 5 |
| **F-05** | Storage-node process crash | Health → `UNREACHABLE` → `OFFLINE` after grace period | Surviving replicas readable | Repair engine restores `RF` on healthy node | Phase 4, 7 |
| **F-06** | Storage-node restart | Node reloads local chunks + identity; returns `HEALTHY` | Committed `.mchk` intact | Health poll detects recovery | Phase 4, 7 |
| **F-07** | Coordinator crash mid-upload | Interrupted upload → `ABORTED` on restart | Committed files untouched | Startup reconciler clears `CREATING`/`RESERVED` | Phase 3, 7 |
| **F-08** | Coordinator crash after commit, before response | Client retries with `Idempotency-Key` and gets `201`/`200` | File safely committed | Idempotency lookup | Phase 3, 11 |
| **F-09** | Coordinator DB unavailable | `/ready` returns `503`; process refuses writes | No split-brain metadata | Restore DB from backup | Phase 3, 10 |
| **F-10** | Database constraint violation | Transaction rolls back; `409`/`500` returned | Metadata invariants preserved | Typed error handling | Phase 3 |
| **F-11** | SQLite `SQLITE_BUSY` | Bounded `busy_timeout` (5s) + short transactions | No lost updates | Retry/timeout error | Phase 3, 11 |
| **F-12** | Node disk full / quota exceeded | Node returns `507`; coordinator tries another node or fails upload | Existing chunks unharmed | Capacity reservation + node quota | Phase 5, 11 |
| **F-13** | External disk consumption on node | Node `statvfs` check detects low free space; health reports reduced free bytes | Prevents ENOSPC corruption | Node-side free-space check | Phase 4, 5 |
| **F-14** | Corrupted `.mchk` payload | `PayloadDigest` / AEAD / `PlaintextDigest` fails; replica → `CORRUPTED` | Corrupted bytes never served | Fallback replica + repair job | Phase 6, 7, 11 |
| **F-15** | Invalid / missing encryption key | Coordinator refuses `/ready` or fails decryption honestly | Data remains encrypted | Restore correct `master.key` | Phase 6, 10 |
| **F-16** | Stale deletion request arrives late | Targets old `generation_id`; new upload uses distinct `generation_id` | New generation untouched | Generation-aware UUIDs | Phase 7, 11 |
| **F-17** | Stale write request arrives late | Node checks `PayloadDigest` or tombstone; rejects mismatch with `409` | Immutable chunk preserved | Idempotency + conflict check | Phase 4, 7 |
| **F-18** | Concurrent repair attempts | `one_live_repair` prevents duplicate jobs | No redundant traffic | Partial unique index | Phase 7, 11 |
| **F-19** | Node flapping | `outage_grace` delays replacement after failed polls | Avoids repair storms | Grace period timer | Phase 7 |
| **F-20** | Node draining | Excluded from new placements; repair migrates chunks off node | Replicas preserved until migrated | `operational_intent = DRAINING` | Phase 7 |
| **F-21** | Insufficient replica destinations | Upload fails with `INSUFFICIENT_REPLICAS`; repair stays `PENDING` | No silent RF downgrade | Strict placement check | Phase 5, 7 |
| **F-22** | Missing final replica | Report no intact recorded source or unavailable observations | Honest error reported | Backoff and reassess | Phase 7, 11 |
| **F-23** | Restored older metadata backup | Recent files absent; missing generations reported `UNRECOVERABLE` | Documented RPO limitation | Backup discipline | Phase 10 |
| **F-24** | Browser auth expiration | API returns `401`; UI redirects to login cleanly | No unauthorized access | Session TTL + login flow | Phase 9, 11 |
| **F-25** | Malformed request / path traversal | API returns `400` (`INVALID_INPUT`) | Filesystem untouched | Input validation | Phase 3, 11 |
| **F-26** | Oversized upload | Rejected with `413` (`PAYLOAD_TOO_LARGE`) | Memory/disk bounded | Stream + body limits | Phase 3, 11 |
