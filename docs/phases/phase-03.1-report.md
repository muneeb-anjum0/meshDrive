# Phase 3.1 Completion Report: Coordinator Hardening and Distributed Storage Preparation

## A. Executive Summary

Phase 3.1 resolved six reliability, security, and architectural issues in `meshdrive-coordinator` before starting Phase 4 (distributed storage nodes). All existing Phase 0 through Phase 3 functionality was preserved, 8 new regression tests were added in `crates/meshdrive-coordinator/tests/hardening_phase_3_1.rs`, and the full workspace verification suite (56 tests total) passes with zero warnings.

## B. Corrected Defects and Architecture Changes

1. **Shutdown Grace Timer (`crates/meshdrive-coordinator/src/startup.rs`):**
   - `CoordinatorRuntime::serve_until` previously wrapped the entire `axum::serve` future in `tokio::time::timeout(grace, server)`.
   - Now `axum::serve(...).with_graceful_shutdown(...)` runs indefinitely while healthy; the `grace` timer starts only after `shutdown_rx` completes. Unexpected server exits without a shutdown signal return `CoordinatorError::Internal` rather than `Ok(())`.
2. **Singleton Lock Ownership (`crates/meshdrive-coordinator/src/lock.rs`, `startup.rs`, `services.rs`, `storage.rs`):**
   - Added `OperationTracker` and RAII `OperationGuard`s covering authoritative coordinator services, download streams, cancellation cleanup tasks, and `spawn_blocking` storage operations.
   - `serve_until` waits for `tracker.wait_until_idle().await` before closing SQLite and dropping `CoordinatorLock`, even if the HTTP grace deadline expires.
3. **Upload Body Idle Timeout (`crates/meshdrive-coordinator/src/config.rs`, `services.rs`, `error.rs`, `meshdrive-protocol/src/error.rs`):**
   - Added `upload_idle_timeout_secs` (default `30`, valid range `1..=86400`).
   - Empty frames do not reset the idle timer; storage processing time is excluded from client idle time. Stalled uploads return HTTP `408 REQUEST_TIMEOUT` and release their upload permit.
4. **Upload Cancellation and Claim Cleanup (`crates/meshdrive-coordinator/src/services.rs`):**
   - Added `UploadCleanupGuard` (`Drop`) to abort cancelled uploads in SQLite while holding an `OperationGuard`, preserving `COMMITTED` states.
   - Added `ClaimWaiterGuard` and switched `claim_waiters` to `Weak<Notify>` with pruning so cancelled waiters never leak entries.
5. **Runtime Bind-Address Validation (`crates/meshdrive-coordinator/src/startup.rs`):**
   - `serve_until` validates `addr.ip().is_loopback()` when `development_mode = true` before binding `TcpListener`.
6. **Payload Encoding vs Storage Transport Boundary (`crates/meshdrive-coordinator/src/storage.rs`, `services.rs`):**
   - Introduced `PayloadTransport` trait for opaque byte operations (`put_immutable_payload`, `get_verified_payload`, `verify_payload`, `inspect_payload`).
   - Moved `encode_dev_payload`, `decode_dev_payload`, and `hash_payload` into `CoordinatorServices`.

```mermaid
flowchart TB
    HTTP["Axum Router (/health, /ready, /api/v1/*)"] --> AUTH["AdminCredential (Bearer)"]
    AUTH --> SVC["CoordinatorServices (Hash, MDDEV01\\0 Encode/Decode, Dedup)"]
    SVC --> TRACK["OperationTracker (Guards CoordinatorLock Lifetime)"]
    SVC --> META["MetadataRepository (SQLite WAL + Write Gate)"]
    SVC --> PT["dyn PayloadTransport (Opaque Bytes)"]
    PT --> ADAPT["LocalPayloadAdapter (Semaphore + spawn_blocking)"]
    ADAPT --> STORE["LocalPayloadStore"]
```

## C. Phase 3 Acceptance Checklist Reconciliation

The original Phase 3 report (`docs/phases/phase-03-report.md`) contained a blanket claim that all 72 Phase 3 criteria passed without enumerating them. The full 72-item checklist text is not stored in this repository, so it cannot be reconstructed item-by-item without fabrication. The implemented Phase 3 capabilities that are directly verifiable in the repository are:

| Area | Status | Relevant Source | Verification Evidence | Limitation |
|---|---|---|---|---|
| SQLite WAL + migrations | Implemented | `crates/meshdrive-coordinator/migrations/0001_initial_metadata.sql`, `metadata.rs` | `migrations_and_integrity.rs` (2 tests) | Single local DB; no automated backup yet |
| Singleton lock + lifecycle | Implemented | `lock.rs`, `startup.rs` | `singleton_and_http.rs` (2 lock tests), `hardening_phase_3_1.rs` | Local filesystem flock only |
| Bearer auth + validation | Implemented | `auth.rs`, `api.rs` | `api_and_files.rs` (`auth_and_health_boundaries`) | Single admin token; no Web UI cookie/CSRF |
| Streaming upload + dedup + idempotency | Implemented | `services.rs`, `metadata.rs` | `api_and_files.rs`, `concurrency_and_recovery.rs`, `hardening_phase_3_1.rs` | Plaintext `MDDEV01\0` in `development_mode` |
| Verified download + scrub | Implemented | `services.rs`, `storage.rs` | `api_and_files.rs`, `singleton_and_http.rs` | Local `RF=1` store only |
| Startup recovery | Implemented | `metadata.rs`, `startup.rs` | `concurrency_and_recovery.rs` | No physical GC yet |

## D. Verification Evidence

| Check | Command | Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | Pass |
| Compilation | `cargo check --workspace --locked` | Pass |
| Clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings` | Pass (0 warnings) |
| Workspace tests | `cargo test --workspace --locked` | Pass (56 tests: 24 core, 2 protocol, 10 storage, 20 coordinator; 0 failed, 0 ignored) |
| Debug & Release builds | `cargo build --workspace --locked` & `--release --locked` | Pass |
| Demos | `local_demo` & `coordinator_demo` | Pass |

## E. Remaining Limitations

- Single local `LocalPayloadStore` (`RF=1`); no distributed `meshdrive-node` or replication yet (Phase 4-5).
- Unencrypted `MDDEV01\0` development payloads (`development_mode = true`); encryption arrives in Phase 6.
- No physical garbage collection or Web UI/CLI yet (Phases 7-9).
