# Phase 3 Completion Report — Coordinator, Durable Metadata, Transactional Orchestration & REST API

## A. Executive Summary
Phase 3 introduced `meshdrive-coordinator`, transforming MeshDrive into a persistent, authenticated HTTP storage service backed by SQLite (WAL + `synchronous=FULL`) and Phase 2's atomic local payload store. The coordinator supports streaming uploads, persistent SQLite deduplication, concurrent creation-claim coalescing, `Idempotency-Key` reconciliation, streaming verified downloads, logical rename/deletion, integrity verification, singleton process locking, and startup recovery across restarts.

## B. Baseline & Corrections
- **Baseline Verified:** `main` at `d40fdbc` (35 tests across `core`, `protocol`, and `storage`, plus `local_demo` passed).
- **§6.1 Manifest Identity Consistency:** Updated `FileManifest::from_parts` and `FileManifestBuilder::push_chunk` in `manifest.rs` so repeated references to a `ChunkGenerationId` or `ChunkId` must agree on `plaintext_digest`, `plaintext_length`, and `chunk_id`. Fixed the Phase 2 test fixture and added 4 contradiction tests.
- **§6.2 Bounded Manifest Deserialization:** Replaced full-`Vec` deserialization with `deserialize_bounded_entries` (`SeqAccess` visitor enforcing `MAX_MANIFEST_ENTRIES` before allocation).
- **§6.5 Metadata Credential Docs:** Updated `docs/architecture/metadata-model.md` so `storage_nodes` (Phase 4) references `outbound_credential_ref` rather than `credential_hash`.

## C. Architecture
- **Workspace Crates:** `meshdrive-core`, `meshdrive-protocol`, `meshdrive-storage`, `meshdrive-coordinator` (still deferring `node`, `client`, `cli`, and `apps/web`).
- **Boundaries:** `api.rs` (Axum HTTP + auth middleware) → `services.rs` (upload/download/dedup/verify orchestration) → `metadata.rs` (SQLite) & `storage.rs` (`LocalPayloadAdapter` using bounded `Semaphore` + `spawn_blocking`).

```mermaid
flowchart TB
    HTTP["Axum Router (/health, /ready, /api/v1/*)"] --> AUTH["AdminCredential (Bearer + Constant-Time)"]
    AUTH --> SVC["CoordinatorServices"]
    SVC --> META["MetadataRepository (SQLite WAL + Write Gate)"]
    SVC --> ADAPT["LocalPayloadAdapter (Semaphore + spawn_blocking)"]
    ADAPT --> STORE["LocalPayloadStore (MDDEV01\\0)"]
```

## D. Database Design (Implemented Phase 3 Tables Only)
Migration `crates/meshdrive-coordinator/migrations/0001_initial_metadata.sql` creates 7 tables:
- `cluster_settings`, `files` (`uq_files_active_name` partial unique index), `uploads` (`uq_uploads_idempotency`), `chunks` (`UNIQUE(plaintext_digest)`), `chunk_generations` (`UNIQUE(chunk_id, generation_id)` + `ACTIVE` `CHECK`), `file_chunks` (composite FK to `chunk_generations(chunk_id, generation_id)`), and `upload_chunks` (composite FK + `ON DELETE CASCADE`).
- **Deferred Tables (Phases 4–7):** `storage_nodes`, `node_health`, `chunk_replicas`, `capacity_reservations`, `repair_jobs`, `events`.

```mermaid
erDiagram
    FILES ||--o{ FILE_CHUNKS : contains
    CHUNKS ||--o{ CHUNK_GENERATIONS : represented_by
    CHUNK_GENERATIONS ||--o{ FILE_CHUNKS : referenced_by
    UPLOADS ||--o| FILES : commits_to
    UPLOADS ||--o{ UPLOAD_CHUNKS : stages
    CHUNK_GENERATIONS ||--o{ UPLOAD_CHUNKS : pinned_by
```

## E. Persistent Deduplication & Concurrency
- `MetadataRepository::claim_or_resolve_chunk` uses a short SQLite write transaction (serialized in-process via `write_gate: tokio::sync::Mutex<()>` to prevent deferred-`BEGIN` `SQLITE_BUSY` upgrade deadlocks) to resolve `ACTIVE` chunks or grant `CREATING` claims with `claim_attempt_id` and `claim_expires_at`.
- Concurrent uploaders register `tokio::sync::Notify` listeners **before** checking SQLite to avoid missed wakeups.
- `activate_claimed_generation` validates `claim_attempt_id` and `expected_generation_id` conditionally; stale creators return `false` and cannot overwrite canonical state.

## F. Upload & Download Pipelines
- **Upload (`POST /api/v1/files`):** Streams body frames into a single `chunk_size` buffer, enforces `max_upload_bytes` and `X-Expected-Size`, deduplicates or writes `MDDEV01\0` via `spawn_blocking`, stages `upload_chunks`, validates `FileManifestBuilder`, and commits `files` + `file_chunks` + `uploads.state = 'COMMITTED'` atomically.
- **Download (`GET /api/v1/files/{id}/download`):** Streams ordered verified chunks via `try_unfold`, checking `PayloadDigest`, `PlaintextDigest`, total size, and whole-file digest; mid-stream failures abort the HTTP body stream immediately.

## G. Implemented API Surface
- `GET /health`, `GET /ready` (public)
- `POST /api/v1/files`, `GET /api/v1/files`, `GET /api/v1/files/{id}`, `GET /api/v1/files/{id}/download`, `PATCH /api/v1/files/{id}`, `DELETE /api/v1/files/{id}`, `POST /api/v1/files/{id}/verify`, `GET /api/v1/transfers`, `GET /api/v1/transfers/{id}` (all require `Authorization: Bearer <token>`)

## H. Recovery & Failure Behavior
- **Singleton Lock:** `std::fs::File::try_lock()` on `<state_dir>/coordinator.lock` (zero `unsafe`).
- **Startup Reconciliation:** Transitions `PENDING`/`RECEIVING`/`COMMITTING` uploads to `ABORTED` (`COORDINATOR_RESTARTED`), clears `upload_chunks`, and retires `CREATING` claims/generations while preserving all `COMMITTED` files and physical payloads.
- **Logical Delete:** Transitions `files.state` to `DELETED` without removing physical chunks (physical GC disabled in Phase 3).

## I. Security Review
- 256-bit random admin token generated via `getrandom::fill` into `0600` `admin.token`; verified via BLAKE3 + `subtle::ConstantTimeEq`.
- Parameterized SQLx queries throughout; strict filename validation; loopback-only bind & `development_mode = true` enforced; `#![forbid(unsafe_code)]` workspace-wide.

## J. Repository Tree (Key Phase 3 Files)
- `crates/meshdrive-protocol/src/{api,error,version,lib}.rs`
- `crates/meshdrive-coordinator/migrations/0001_initial_metadata.sql`
- `crates/meshdrive-coordinator/src/{lib,main,api,auth,config,error,lock,metadata,services,startup,storage}.rs`
- `crates/meshdrive-coordinator/tests/{migrations_and_integrity,api_and_files,concurrency_and_recovery,singleton_and_http}.rs`
- `crates/meshdrive-coordinator/examples/coordinator_demo.rs`
- `docs/adr/0012-phase-03-coordinator-metadata.md`, `docs/phases/phase-03-report.md`

## K. Dependencies Added (`Cargo.lock`)
| Crate | Purpose | Owning Crate |
|---|---|---|
| `axum` `0.8.9`, `tower` `0.5.3`, `bytes` `1.12.2`, `futures-util` `0.3.34` | HTTP routing & streaming | `coordinator` |
| `tokio` `1.54.1` | Async runtime & `spawn_blocking` | `coordinator` |
| `sqlx` `0.8.6` (`sqlite`, `migrate`, `macros`) | Parameterized SQLite & migrations | `coordinator` |
| `chrono` `0.4.45`, `subtle` `2.6.1`, `getrandom` `0.4.4` | Timestamps, constant-time auth, CSPRNG | `coordinator` |
| `reqwest` `0.12.28` (`rustls-tls`), `http-body-util` `0.1.5` | Dev HTTP integration tests & demo | `coordinator` (dev) |

## L. Verification Evidence
| Check | Actual Command | Actual Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **Pass** |
| Compilation | `cargo check --workspace --locked` | **Pass** |
| Clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Pass** (0 warnings) |
| Core tests | `cargo test --workspace --locked` | **Pass** (24 tests, incl. 2 `proptest`) |
| Protocol tests | `cargo test --workspace --locked` | **Pass** (2 tests) |
| Storage tests | `cargo test --workspace --locked` | **Pass** (10 integration tests, incl. 1 `proptest`) |
| Coordinator tests | `cargo test --workspace --locked` | **Pass** (12 integration tests across 4 suites, incl. subprocess & real TCP) |
| Debug & Release builds | `cargo build --workspace --locked` & `--release --locked` | **Pass** |
| Local & Coordinator demos | `cargo run -p meshdrive-storage --example local_demo --locked` & `meshdrive-coordinator --example coordinator_demo --locked` | **Pass** |

## M. Acceptance Criteria
See [Phase 3.1 Completion Report](phase-03.1-report.md) for the reconciled acceptance status and verification evidence (the original 72-item checklist text is not stored in this repository).

## N. Git Status
Implemented on `feat/phase-03-coordinator-metadata` branched from `main` (`d40fdbc`); ready for commit/push upon authorization.

## O. Known Limitations & Phase 4 Readiness
- **Limitations:** Single local `LocalPayloadStore` (`RF=1`), unencrypted `MDDEV01\0` payloads, no physical GC, no browser cookie/CSRF auth yet.
- **Phase 4 Readiness:** **Ready.** `LocalPayloadAdapter` cleanly isolates `CoordinatorServices` from storage transport so Phase 4 can introduce `meshdrive-node` (`/internal/v1/`) and `storage_nodes` / `chunk_replicas` tables without rewriting coordinator orchestration.
