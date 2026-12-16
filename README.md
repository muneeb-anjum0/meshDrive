# MeshDrive

MeshDrive is a self-hosted distributed storage engine written in Rust. It pools spare disk space across multiple machines into a single logical storage layer with content-addressed chunking, deduplication, encryption, and replica repair.

> **Status: Phase 3.1 complete (hardened coordinator, SQLite metadata, REST API, and transport boundary)**
>
> You can start a local MeshDrive coordinator, authenticate with a bearer token, stream-upload files into SQLite-tracked persistent deduplication and immutable local chunk storage, list/inspect/rename/delete/verify files, stream-download verified bytes, and restart the coordinator without losing committed files.
>
> **Not implemented yet:** Distributed storage nodes, multi-node replication, XChaCha20-Poly1305 encryption, physical garbage collection, the full CLI, and the React web UI are still ahead in Phases 4 through 9. Phase 3 runs in explicit development mode (`development_plaintext_v1`) bound to loopback only, so do not store sensitive files with it yet.

## Current Architecture (Phase 3.1)

```mermaid
flowchart LR
    CLIENT["HTTP Client (Bearer Token)"] -->|"/api/v1/"| API["Axum REST API"]
    API --> SVC["Coordinator Services (MDDEV01\\0 Encode/Decode)"]
    SVC --> DB[("SQLite (WAL + FULL)")]
    SVC --> PT["PayloadTransport (Opaque Bytes)"]
    PT -->|"spawn_blocking (bounded)"| STORE["LocalPayloadStore (hard_link + sync_all)"]
```

## Build, Test, and Demonstrations

Requires Rust `1.100.1` (pinned in `rust-toolchain.toml` with `rustfmt` and `clippy`).

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo run -p meshdrive-storage --example local_demo --locked
cargo run -p meshdrive-coordinator --example coordinator_demo --locked
```

## Implemented Coordinator Endpoints (Phase 3)

- `GET /health` and `GET /ready` (public liveness and readiness probes)
- `POST /api/v1/files` (streaming upload with `X-File-Name`, optional `Idempotency-Key`, `X-Expected-Size`, `X-Expected-Digest`)
- `GET /api/v1/files` and `GET /api/v1/files/{id}` (paginated listing, search, and bounded manifest inspection)
- `GET /api/v1/files/{id}/download` (verified streaming download with `X-MeshDrive-File-Digest`)
- `PATCH /api/v1/files/{id}` and `DELETE /api/v1/files/{id}` (logical rename and idempotent logical delete)
- `POST /api/v1/files/{id}/verify` (server-side chunk and whole-file integrity scrub)
- `GET /api/v1/transfers` and `GET /api/v1/transfers/{id}` (upload operation status)

## Target Architecture (Phases 4-13)

```mermaid
flowchart TB
    CLI["Rust CLI (meshdrive)"]
    WEB["React Web UI"]

    CLI -->|"/api/v1/ (Bearer)"| COORD
    WEB -->|"/api/v1/ (Cookie + CSRF)"| COORD

    subgraph COORD["MeshDrive Coordinator (Rust + Axum)"]
        CORE["Chunking · BLAKE3 · XChaCha20-Poly1305 · Placement · Repair"]
    end

    COORD --> DB[("SQLite (WAL)")]
    COORD -->|"/internal/v1/ (Node Token)"| N1["Storage Node A"]
    COORD -->|"/internal/v1/ (Node Token)"| N2["Storage Node B"]
    COORD -->|"/internal/v1/ (Node Token)"| N3["Storage Node C"]
```

## Security and Known Limitations

- Phase 3 stores unencrypted `MDDEV01\0` development payloads on one local store (effective replication factor is `1`, so there is no node-loss redundancy yet).
- The coordinator binds to loopback (`127.0.0.1`) by default and requires `development_mode = true`.
- Physical garbage collection is disabled in Phase 3; logically deleted files retain their physical chunks on disk.
- Losing the coordinator's SQLite database without backups makes stored chunks unrecoverable.

## Docs

- [Documentation Index](docs/index.md)
- [Product Requirements & MVP Scope](docs/product/requirements.md)
- [Architecture Overview](docs/architecture/overview.md) and [System Invariants](docs/architecture/invariants.md)
- [Metadata Model](docs/architecture/metadata-model.md) and [Storage Format](docs/architecture/storage-format.md)
- [Client API](docs/api/client-api.md) and [Security Threat Model](docs/security/threat-model.md)
- [Roadmap](docs/roadmap.md), [Phase 3 Report](docs/phases/phase-03-report.md), and [Phase 3.1 Report](docs/phases/phase-03.1-report.md)

## Contributing

See [Environment Setup](docs/development/environment.md), [Workflow](docs/development/technology-stack.md), and [CONTRIBUTING.md](CONTRIBUTING.md).
