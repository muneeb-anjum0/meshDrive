# MeshDrive

MeshDrive is a self-hosted distributed storage engine written in Rust. It pools spare disk space across multiple machines into a single logical storage layer with content-addressed chunking, deduplication, encryption, and replica repair.

> **Status: Phase 2 complete (local storage engine)**
>
> Streaming 4 MiB chunking, BLAKE3 hashing, ordered manifest validation, atomic no-replace (`hard_link`) payload persistence, session-scoped deduplication, and verified file reconstruction are implemented and tested.
>
> **Not implemented yet:** Distributed storage nodes, SQLite coordinator metadata, replication, XChaCha20-Poly1305 encryption, the CLI, and the React web UI are still ahead in Phases 3 through 9. Phase 2 writes unencrypted development payloads (`MDDEV01\0`), so do not store sensitive files with it yet.

## Why I'm Building This

If you have a few machines lying around (a desktop, a laptop, a small home server), their storage sits isolated. Moving files around by hand and keeping track of backups gets messy fast. MeshDrive puts one logical storage layer over those disks so you can upload and retrieve files from one place while the coordinator handles chunking, encryption, replication, and recovery in the background.

## Current Architecture (Phase 2)

```mermaid
flowchart LR
    IN["Byte Stream (Read)"] --> CHUNK["stream_chunks (<= 4 MiB)"]
    CHUNK --> HASH["BLAKE3 Plaintext & File Digest"]
    HASH --> DEDUP["Session DevDeduplicationIndex"]
    DEDUP -->|"New"| DEV["MDDEV01\\0 Payload"]
    DEV --> STORE["LocalPayloadStore (hard_link + sync_all)"]
    DEDUP -->|"Hit (verified)"| MAN["FileManifestBuilder"]
    STORE --> MAN
    MAN --> REC["Verified Reconstruction"]
```

## Build, Test, and Local Demo

Requires Rust `1.100.1` (pinned in `rust-toolchain.toml` with `rustfmt` and `clippy`).

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo run -p meshdrive-storage --example local_demo --locked
```

## Target Architecture (Phases 3-13)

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

Once complete, the MVP will include:
- A coordinator that manages node enrollment, health polling, quotas, and draining.
- Fixed-size 4 MiB chunking with BLAKE3 digests, deduplication, XChaCha20-Poly1305 encryption, and default `RF=2` replication across distinct nodes.
- Crash-safe SQLite metadata (WAL mode), capacity reservations, fallback reads on node failure, corruption detection, and bounded background repair.
- A Rust CLI (`meshdrive`) and a React + TypeScript web UI backed by the same `/api/v1/` API.

## Tech Stack

- **Backend & CLI:** Rust, Tokio, Axum, Reqwest (`rustls`), Clap, Serde, SQLx + SQLite, BLAKE3, `chacha20poly1305`, Tracing, `thiserror`/`anyhow`.
- **Web UI:** React, TypeScript, Vite, Tailwind CSS, Vitest, Playwright, `openapi-typescript`.
- **Deployment:** Linux (Fedora target), Docker, and Docker Compose for a 3-node local dev cluster.

## Security and Known Limitations

- Storage nodes never receive plaintext keys or original filenames. The coordinator encrypts chunks with XChaCha20-Poly1305 before sending them out, authenticates CLI requests with Bearer tokens, and authenticates browser sessions with `HttpOnly; SameSite=Lax` cookies plus CSRF tokens.
- The coordinator is trusted and sees plaintext during upload/download. Plaintext BLAKE3 hashes in SQLite also reveal chunk equality across files, so MeshDrive is not zero-knowledge storage.
- The coordinator is a single point of failure and a data-plane bottleneck in the MVP (no Raft or multi-coordinator HA).
- Losing the coordinator's SQLite database or `master.key` without backups makes stored chunks unrecoverable.
- Physical garbage collection is manual in the MVP (`maintenance gc --dry-run/--execute`) so data safety comes first.
- Running 3 Docker containers on one host disk tests process and network failures, not physical disk failure.

## Docs

- [Documentation Index](docs/index.md)
- [Product Requirements & MVP Scope](docs/product/requirements.md)
- [Architecture Overview](docs/architecture/overview.md) and [System Invariants](docs/architecture/invariants.md)
- [Metadata Model](docs/architecture/metadata-model.md) and [Storage Format](docs/architecture/storage-format.md)
- [Client API](docs/api/client-api.md) and [Security Threat Model](docs/security/threat-model.md)
- [Roadmap](docs/roadmap.md) and [Phase 2 Report](docs/phases/phase-02-report.md)

## Contributing

See [Environment Setup](docs/development/environment.md), [Workflow](docs/development/technology-stack.md), and [CONTRIBUTING.md](CONTRIBUTING.md).
