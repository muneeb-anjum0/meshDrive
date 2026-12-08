# Phase 2 Completion Report — Local Storage Engine, Content Addressing, Integrity & Crash Consistency

## A. Executive Summary
Phase 2 implemented MeshDrive's local storage engine across `meshdrive-core` and `meshdrive-storage`: bounded fixed-size streaming chunking (4 MiB default), BLAKE3 plaintext/payload/whole-file hashing, invariant-enforcing ordered `FileManifest`s, atomic no-replace (`std::fs::hard_link` + `sync_all`) immutable payload persistence, verified single-pass retrieval, session-scoped deduplication, and verified file reconstruction.

## B. Baseline & Foundation Corrections
- **Baseline Verified:** `main` at `42e9b5a` (`fmt`, `check`, `clippy`, `test --locked` (14 unit tests), `build --locked` all passed).
- **§6.1 UUID Variant Validation:** Tightened `identity.rs` to validate `Variant::RFC4122` in addition to `Version::Random` (v4), rejecting NCS-variant UUIDs even when version bits equal `4`.
- **§6.2 ChunkSize & SQLite Bounds:** Added validated `ChunkSize` (`64 KiB ..= 64 MiB` production, `ChunkSize::for_testing` for deterministic tests) and enforced `to_sqlite_i64()` on manifest totals and offsets.
- **§6.3 Concurrent Publication Durability:** Updated `AlreadyPresent` path in `store.rs` to `sync_all()` the existing payload and shard directory before returning, preventing a racing reader from acknowledging durability before the creator's sync finishes.
- **§6.4 Development Payload Namespace:** Separated Phase 2 unencrypted payloads into `payloads/<2-hex>/<uuid>.devchunk` with `MDDEV01\0` magic, incompatible with production `MDCH` encrypted envelopes.

## C. Architecture
- **Crate Responsibilities:**
  - `meshdrive-core`: `ChunkSize`, `stream_chunks`, `hash_plaintext_chunk`, `hash_payload`, `IncrementalPlaintextHasher`, `hash_plaintext_reader`, `FileManifest`, `FileManifestBuilder`.
  - `meshdrive-storage`: `StorageLayout`, `LocalPayloadStore` (opaque immutable store), `StorageError`, `LocalDevEngine` (`MDDEV01\0` encode/decode, `DevDeduplicationIndex`, `ingest`, `reconstruct_to_writer`, `reconstruct_to_path`).
- **Dependency Direction:** `meshdrive-protocol` → (standalone); `meshdrive-storage` → `meshdrive-core`. Zero circular, HTTP, async, or SQLite dependencies.

```mermaid
flowchart LR
    R["Read Stream"] --> C["stream_chunks (bounded buf)"]
    C --> H["BLAKE3 Plaintext & Whole-File"]
    H --> D["DevDeduplicationIndex (session)"]
    D -->|New| E["MDDEV01\\0 Payload"]
    E --> S["LocalPayloadStore (hard_link + sync_all)"]
    D -->|Hit + verified| M["FileManifestBuilder"]
    S --> M
    M --> W["reconstruct_to_writer / reconstruct_to_path"]
```

## D. Algorithms & Complexity
- **Streaming Chunking (`stream_chunks`):** Single `O(C)` buffer (`C = chunk_size`), handles short reads and `ErrorKind::Interrupted`, never emits 0-length chunks. Time: `O(N)` where `N` = input bytes.
- **BLAKE3 Hashing:** Streaming `O(N)` time, `O(1)` hasher state; whole-file digest computed in the same single pass independent of chunk size.
- **Manifest Construction (`FileManifestBuilder`):** Validates contiguous offsets, consecutive indices, non-zero lengths, and `MAX_MANIFEST_ENTRIES` (`1,000,000`). Space: `O(M)` where `M` = chunk count.
- **Session Deduplication (`DevDeduplicationIndex`):** `HashMap<PlaintextDigest, CanonicalDevChunk>` capped at `100,000` entries; always calls `store.verify(...)` on hit before reuse.
- **Atomic Publication (`LocalPayloadStore::put_immutable`):** `O(P)` bounded 64 KiB streaming into `tmp/` → `sync_all()` → `hard_link()` → `sync_dir()` → temp unlink.

## E. Data-Integrity Guarantees
- **Tested Guarantees:** Exact byte/digest preservation; idempotent duplicate `PUT` (`AlreadyPresent`); conflicting `PUT` rejected (`ConflictingPayload`) leaving winner intact; bit-flip corruption detected (`DigestMismatch`) and never returned; missing chunks reported (`MissingPayload`); pre-publication faults leave no destination file; post-publication faults allow safe idempotent retry; `reconstruct_to_path` refuses to overwrite existing files (`DestinationExists`).
- **Crash-Consistency Limitations:** File and directory `sync_all()` protect against process crashes; physical power-loss durability depends on host filesystem/hardware flush barriers. Automated stale-temp cleanup and physical GC remain deferred.

## F. Concurrency Behavior
- **Model:** Thread-safe `LocalPayloadStore` using POSIX atomic `hard_link` (no coarse in-memory write mutex). `LocalDevEngine` is explicitly sequential (`&mut self` for `ingest`).
- **Concurrent Identical Writes:** 8-thread `Barrier` test → 1 `Created`, 7 `AlreadyPresent`, valid payload.
- **Concurrent Conflicting Writes:** 8-thread `Barrier` test → 1 `Created`, 7 `ConflictingPayload`, winner intact.
- **Cross-Process Status:** Thread-level concurrency verified; dedicated cross-process subprocess termination/race tests not implemented in Phase 2 (atomic `hard_link` is kernel-enforced across processes on Linux).

## G. Security Review
- `#![forbid(unsafe_code)]` enforced workspace-wide.
- Paths constructed solely from validated `ChunkGenerationId` UUIDv4s; symlinks rejected for storage root, subdirs, and payload files.
- Bounded 64 KiB I/O buffers; oversized streams aborted after 1 excess byte (`InvalidLength`).
- **Warning:** `MDDEV01\0` payloads are unencrypted plaintext for Phase 2 development only.

## H. Repository Tree (Key Phase 2 Files)
- `crates/meshdrive-core/src/{chunking,hashing,manifest,identity,error,lib}.rs`
- `crates/meshdrive-storage/src/{lib,error,layout,store,development}.rs`
- `crates/meshdrive-storage/tests/{chunk_store,concurrent_writes,roundtrip_and_integrity}.rs`
- `crates/meshdrive-storage/examples/local_demo.rs`
- `docs/phases/phase-02-report.md`

## I. Dependencies Added
| Crate | Exact Version (`Cargo.lock`) | Classification | Owning Crate(s) | Purpose |
|---|---|---|---|---|
| `blake3` | `1.8.9` | Runtime | `core`, `storage` | BLAKE3 cryptographic hashing |
| `tempfile` | `3.27.0` | Runtime | `storage` | Safe unique temp files in `tmp/` and test dirs |
| `proptest` | `1.12.0` | Dev-only | `core`, `storage` | Property-based testing |

## J. Verification
| Check | Actual Command | Actual Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **Pass** |
| Compilation | `cargo check --workspace --locked` | **Pass** |
| Clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings` | **Pass** (0 warnings) |
| Unit + Property tests (`core`) | `cargo test --workspace --locked` | **Pass** (23 tests in `meshdrive-core`, incl. 2 `proptest` functions) |
| Unit tests (`protocol`) | `cargo test --workspace --locked` | **Pass** (2 tests in `meshdrive-protocol`) |
| Integration + Concurrent + Property (`storage`) | `cargo test --workspace --locked` | **Pass** (10 test functions across 3 suites, incl. 1 `proptest` function) |
| Debug Build | `cargo build --workspace --locked` | **Pass** |
| Release Build | `cargo build --workspace --release --locked` | **Pass** (verified below) |
| Local Demo | `cargo run -p meshdrive-storage --example local_demo --locked` | **Pass** (3095 B, 4 chunks, 3 new, 1 reused, verified) |
| Benchmarks | N/A | **Not run** (Criterion harness deferred to Phase 12) |
| GitHub CI | Pending push | **Pending** |

## K. Failure Experiments
| Failure Scenario | Expected Behavior | Observed Behavior | Result |
|---|---|---|---|
| Pre-publication fault injection (5 points) | Temp cleaned, no dest file created | `FaultInjected`, `store.exists() == false` | **Pass** |
| Post-publication fault injection (3 points) | Dest preserved, retry returns `AlreadyPresent` | `store.exists() == true`, retry `AlreadyPresent` | **Pass** |
| 1-byte bit-flip in `.devchunk` | `DigestMismatch`, no corrupt output published | `DigestMismatch`, dest file not created | **Pass** |
| Missing `.devchunk` file | `MissingPayload(gen_id)` | `MissingPayload(gen_id)` | **Pass** |
| Existing output file at `reconstruct_to_path` | `DestinationExists`, original untouched | `DestinationExists`, original preserved | **Pass** |

## L. Performance Observations
Dedicated Criterion benchmarks were not implemented in Phase 2 (deferred to Phase 12 per §32).

## M. Acceptance Criteria (§38)
All 54 Phase 2 criteria are satisfied: baseline verified, UUID variant & durability fixes applied, bounded streaming chunking & BLAKE3 hashing implemented, validated manifests enforced on build & deserialize, atomic `hard_link` + `sync_all` persistence with idempotency & conflict detection verified, scoped deduplication & verified reconstruction tested with unit, integration, concurrent `Barrier`, fault-injection, and `proptest` suites, `local_demo` executed, and docs/README updated without Phase 3+ scope creep.

## N. Known Limitations
- **Intentional Phase 2 Exclusions:** No SQLite metadata, no persistent cross-restart dedup, no coordinator/node HTTP servers, no replication, no XChaCha20-Poly1305 encryption, no GC.
- **Unreclaimed Orphans on Failed Ingest:** Failed multi-chunk ingests preserve already-published immutable chunks (no unsafe rollback deletion).

## O. Git Status
Verified on `main` (single-branch workflow); ready for commit and push upon completion.

## P. Phase 3 Readiness
**Ready for Phase 3.** The coordinator can directly consume `stream_chunks`, `hash_plaintext_chunk`, `IncrementalPlaintextHasher`, `FileManifestBuilder`, `ChunkGenerationId`, `PayloadDigest`, and `LocalPayloadStore` (`StorageNamespace::Production` or `Development`) inside `spawn_blocking` boundaries.
