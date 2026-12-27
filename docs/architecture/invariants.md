# Formal System Invariants

## Phase 7 implementation

Replacement copies preserve the authenticated bytes. Claims and reservations are fenced. Retirement checks live RF and post-drain verification. Physical deletion remains disabled. See [recovery](../architecture/recovery-repair.md).

Each generation has one immutable format. Secure replicas share the same authenticated envelope and must pass verification before reuse. See [secure operation](../security/secure-cluster.md).

One active coordinator owns each state directory. Each generation has at most one placement per node. Every committed reference carries a fixed replication requirement. Only confirmed placements can be read. A health observation alone cannot prove payload integrity.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

| ID | Name | Description | Responsible Component | Enforcement Mechanism | Violation Scenario | Verification Test |
|---|---|---|---|---|---|---|
| **INV-001** | Manifest Integrity | Every `COMMITTED` file references a valid, contiguous, ordered manifest (`0..N-1`). | Metadata Repo / Orchestrator | FK constraints + `PRIMARY KEY (file_id, chunk_index)` + commit validation | Partial manifest written on crash | Unit + Phase 3 integration |
| **INV-002** | Replica Uniqueness | A chunk generation never counts multiple replicas on the same `NodeId` toward `RF`. | Placement Engine / Metadata | `PRIMARY KEY (generation_id, node_id)` + distinct node filter | Buggy placement picks same node twice | Unit + Phase 5 property test |
| **INV-003** | Commit Safety | A file cannot become `COMMITTED` unless every chunk has `>= RF` `CONFIRMED` replicas. | Storage Orchestrator | Pre-commit SQLite assertion inside commit transaction | Upload commits with 1/2 replicas | Phase 5 integration test |
| **INV-004** | Immutable Payloads | Published `.mchk` files cannot be silently overwritten with conflicting bytes. | Storage Node | Existence check + `PayloadDigest` compare → `409 Conflict` | Stale/corrupt overwrite attempt | Phase 2 & 4 integration |
| **INV-005** | Integrity Verification | Corrupted or unauthenticated bytes are never returned as valid. | Storage Orchestrator | `PayloadDigest` + AEAD tag + `PlaintextDigest` on every chunk read | Tampered `.mchk` file on node | Phase 2, 6, 11 fault test |
| **INV-006** | Safe Reclamation | Physical GC never deletes a generation referenced by committed files, active uploads, or pinned downloads. | Metadata Repo / GC | `file_chunks` + `upload_chunks` + memory pin check + `DELETING` state + `ChunkGenerationId` | Delayed delete vs re-upload | Phase 7 & 11 concurrency test |
| **INV-007** | Bounded Resources | Uploads, downloads, health checks, and repairs use bounded memory and concurrency. | Coordinator / Node | Fixed 4 MiB buffers, `Semaphore`s, HTTP body limits | 100 concurrent large uploads OOM | Phase 11 & 12 stress test |
| **INV-008** | Secret Isolation | Storage nodes never receive the master decryption key or plaintext filenames. | Crypto / Node Protocol | Coordinator-only key loading; opaque `generation_id` on wire | Key leaked in node request | Phase 6 & 11 security test |
| **INV-009** | Interface Parity | CLI and Web UI resolve to identical `/api/v1/` backend semantics. | API / CLI / Web UI | Shared REST API + OpenAPI contract | UI calculates different capacity | Phase 8 & 9 E2E tests |
| **INV-010** | Capacity Safety | Concurrent placements cannot silently overcommit node quotas. | Placement / Node Quota | Persisted `capacity_reservations` + node-side `507` enforcement | Two concurrent uploads fill disk | Phase 5 & 11 concurrency test |
| **INV-011** | No Silent Downgrade | Uploads fail rather than silently lowering `RF` when nodes are unavailable. | Placement Engine | Strict `eligible.len() >= rf` check | 1 of 2 nodes down during upload | Phase 5 integration test |
| **INV-012** | Singleton Coordinator | Two coordinator processes cannot run against the same SQLite state directory. | Coordinator Startup | Exclusive `flock` on `coordinator.lock` | Accidental double-start | Phase 3 & 10 integration |
