# Repository & Cargo Workspace Architecture

## Phase 8 implementation

`crates/meshdrive-client` contains the reusable SDK. `crates/meshdrive-cli` builds meshdrive. `deploy/cli_roundtrip.py` is a JSON consumer. See [ADR 0018](../adr/0018-client.md).

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Lean Cargo Workspace Structure

To avoid unnecessary package fragmentation while preserving clean dependency boundaries, the workspace uses **7 focused crates**:

```mermaid
flowchart BT
    CORE["meshdrive-core<br/>(Domain, Chunking, BLAKE3, Crypto Envelope, Placement)"]
    PROTO["meshdrive-protocol<br/>(API & Node Wire DTOs, Error Codes)"]
    STORAGE["meshdrive-storage<br/>(Node Local Atomic FS Store)"]
    CLIENT["meshdrive-client<br/>(Typed /api/v1/ HTTP Client)"]
    COORD["meshdrive-coordinator<br/>(Axum API, SQLite Repo, Repair, Health)"]
    NODE["meshdrive-node<br/>(Node Daemon)"]
    CLI["meshdrive-cli<br/>(Clap CLI Binary)"]

    PROTO --> CORE
    STORAGE --> CORE
    CLIENT --> PROTO
    COORD --> CORE
    COORD --> PROTO
    COORD --> STORAGE
    NODE --> CORE
    NODE --> PROTO
    NODE --> STORAGE
    CLI --> CLIENT
    CLI --> PROTO
```

### Rationale for Consolidation
- `meshdrive-crypto` is kept as a cohesive module inside `meshdrive-core` (isolated behind feature flags or module boundaries) rather than a tiny standalone crate.
- `meshdrive-metadata` is kept as a cohesive module (`metadata/`) inside `meshdrive-coordinator`, since only the coordinator owns SQLite.
- `meshdrive-coordinator` depends on `meshdrive-storage` only if needed for Phase 3's temporary local adapter (removed or feature-gated once Phase 4 introduces remote nodes).
- **Zero Circular Dependencies:** Domain logic in `meshdrive-core` has zero dependencies on `axum`, `sqlx`, `reqwest`, `clap`, or `react`.

## 2. Workspace Conventions
- **Rust Edition:** Stable Rust (2021 or 2024 edition pinned via `rust-toolchain.toml` in Phase 1).
- **Lockfiles:** Both `Cargo.lock` and `apps/web/package-lock.json` are committed.
- **Safety:** `#![forbid(unsafe_code)]` across all workspace crates unless an ADR explicitly approves an exception.
- **Lints:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`.
