# MeshDrive

**MeshDrive** is a self-hosted distributed storage engine written in Rust that pools spare storage across multiple independent computers into a single logical storage layer.

> **Current Project Status:** **Phase 2 (Local Storage Engine — Implemented & Verified).**
> Streaming 4 MiB chunking, BLAKE3 hashing, validated ordered manifests, atomic no-replace (`hard_link`) payload persistence, scoped session deduplication, integrity verification, and verified file reconstruction are implemented and tested.
>
> **Not Yet Implemented:** Distributed storage nodes, persistent SQLite metadata, replication, XChaCha20-Poly1305 encryption, full CLI, and React Web UI are **not implemented yet**. Phase 2 development payloads (`MDDEV01\0`) are **unencrypted** and must **not** be used for sensitive data.

---

## Problem Statement

Storage across personal machines and homelab nodes is fragmented—users manually copy files, track where data lives, and manage backups ad hoc. MeshDrive provides a unified logical storage pool with streaming content-addressed chunking, deduplication, authenticated encryption, configurable replication, integrity verification, and automated replica repair.

## Planned MVP Capabilities

- **Cluster Management:** Enroll independent storage nodes with stable identities, per-node quotas, health polling, and safe draining.
- **Distributed Storage:** Fixed-size 4 MiB streaming chunking, BLAKE3 plaintext digests, deduplication, XChaCha20-Poly1305 authenticated chunk encryption, and `RF=2` replication across distinct nodes.
- **Reliability & Recovery:** Crash-safe SQLite metadata (WAL), persisted capacity reservations, fallback replica retrieval, corruption detection, bounded background repair, and conservative generation-aware garbage collection.
- **Dual Interfaces:** A Rust CLI (`meshdrive`) and a React + TypeScript Web UI consuming the exact same `/api/v1/` coordinator REST API.

## Implemented Local Storage Architecture (Phase 2)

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

### Build, Test & Local Demo Commands

Prerequisites: Rust `1.100.1` (managed via `rust-toolchain.toml` with `rustfmt` and `clippy`).

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo run -p meshdrive-storage --example local_demo --locked
```

## Planned Target Architecture (Phases 3–13)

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

## Proposed Technology Stack

- **Core & Services:** Rust (stable), Tokio, Axum, Reqwest (`rustls`), Clap, Serde, SQLx + SQLite, BLAKE3, `chacha20poly1305` (XChaCha20-Poly1305), Tracing, `thiserror`/`anyhow`.
- **Web UI:** React, TypeScript, Vite, Tailwind CSS, Vitest, Playwright, `openapi-typescript`.
- **Deployment:** Linux (Fedora target), Docker & Docker Compose (3-node local dev cluster).

## Security Model Summary

- **Single-Administrator Auth:** Bearer token for CLI (`0600` config/env), same-origin `HttpOnly; SameSite=Lax` cookie + CSRF token for Web UI, and distinct per-node bearer tokens for `/internal/v1/`.
- **Encryption at Rest:** Coordinator encrypts chunks with XChaCha20-Poly1305 before transmission; storage nodes never receive plaintext keys or filenames.
- **Honest Limitations:** The coordinator is trusted and processes plaintext; plaintext BLAKE3 hashes in SQLite reveal chunk equality; MeshDrive is not zero-knowledge storage.

## Known MVP Limitations

- Single coordinator (SPOF and data-plane bottleneck; no Raft/multi-coordinator HA).
- Loss of coordinator SQLite DB or `master.key` without backups permanently loses access to stored chunks.
- Physical garbage collection is manual/explicit in MVP (`maintenance gc --dry-run/--execute`) to prioritize data safety.
- Multi-container Docker tests on a single host disk do not protect against physical disk failure.

## Documentation

See the [Documentation Index](docs/index.md) for the complete Phase 0 specification:
- [Product Requirements & MVP Scope](docs/product/requirements.md)
- [Architecture Overview](docs/architecture/overview.md) & [Formal Invariants](docs/architecture/invariants.md)
- [Metadata Model](docs/architecture/metadata-model.md) & [Storage Format](docs/architecture/storage-format.md)
- [API Contracts](docs/api/client-api.md) & [Security Threat Model](docs/security/threat-model.md)
- [Roadmap](docs/roadmap.md) & [Phase 0 Completion Report](docs/phases/phase-00-report.md)

## Contributing

MeshDrive is currently progressing through controlled engineering phases. See [Environment & Phase 1 Setup](docs/development/environment.md) and [Technology Stack & Workflow](docs/development/technology-stack.md).
