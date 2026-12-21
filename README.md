# MeshDrive

MeshDrive pools storage from independent Rust daemons behind a single coordinator API. The coordinator remembers which node holds each immutable chunk, so clients need only a filename and a file ID. This development build supports persistent deduplication, verified streaming and single-copy distributed placement. **Use disposable, non-sensitive files.** Payloads and bearer tokens cross the development network in plaintext.

## Running a cluster

Use Linux, Rust 1.100.1, a C toolchain and Python 3.11+. Compose additionally uses Docker Compose v2 or later, GNU strip and ldd. Run from the checkout as a regular user.

```bash
cargo build --workspace --locked
python3 deploy/demo.py
python3 deploy/demo.py --docker
python3 deploy/demo.py --cluster "$HOME/meshdrive-lab"
```

The native and Docker smoke tests each create three nodes and a coordinator, verify a 9 MiB transfer, restart all four, check deduplication and stop an owner. Each verifies that a duplicate upload fails while the owner is offline and that retrieval recovers after restart. They remove their temporary clusters. The last command provisions a **new** persistent Compose directory and leaves it running. See [deployment](docs/deployment/deployment-model.md) for startup and cleanup.

From the persistent directory, upload and retrieve a file with curl. This example passes the admin header through stdin to keep it out of process arguments.

```bash
cd "$HOME/meshdrive-lab"
base="http://127.0.0.1:$(sed -n 's/^PORT=//p' .env)/api/v1"
mesh_request() {
  python3 -c 'import tomllib; print("Authorization: Bearer", tomllib.load(open("c/config.toml","rb"))["admin_token"])' |
    curl --fail --silent --show-error --header @- "$@"
}
mesh_request "$base/cluster"
printf 'MeshDrive test\n' > sample.txt
mesh_request -H 'X-File-Name: sample.txt' --data-binary @sample.txt "$base/files" > result.json
id=$(python3 -c 'import json; print(json.load(open("result.json"))["file_id"])')
mesh_request "$base/files/$id/download" -o restored.txt && cmp sample.txt restored.txt
```

## Current architecture

```mermaid
flowchart LR
    Client -->|Bearer| Coordinator
    Coordinator --> SQLite[(SQLite WAL)]
    Coordinator -->|HTTP| A[Node A]
    Coordinator -->|HTTP| B[Node B]
    Coordinator -->|HTTP| C[Node C]
```

### Upload

```mermaid
sequenceDiagram
    Client->>Coordinator: POST file stream
    loop Each plaintext chunk
        Coordinator->>SQLite: Resolve digest and generation
        alt Existing active generation
            Coordinator->>Node: Verify confirmed object
            Node-->>Coordinator: Generation, length and digest evidence
        else New generation
            Coordinator->>SQLite: Claim and record WRITING
            Coordinator->>Node: PUT encoded object with expected owner
            Node-->>Coordinator: Durable receipt or reconciled verification
            Coordinator->>SQLite: Confirm and activate
        end
    end
    Coordinator->>SQLite: Check receipts and commit manifest
    Coordinator-->>Client: File ID on success
```

### Download

```mermaid
flowchart LR
    Manifest --> Placement --> GET --> BLAKE3 --> Decode --> PlaintextCheck
    PlaintextCheck --> Last{Last chunk?}
    Last -->|No| Stream[Send verified chunk]
    Stream --> Placement
    Last -->|Yes| Whole{File size and digest valid?}
    Whole -->|Yes| Finish[Release final frame]
    Whole -->|No| Fail[Abort transfer]
```

### Health polling

```mermaid
stateDiagram-v2
    [*] --> Healthy: verified enrollment
    Healthy --> Unreachable: failure below threshold
    Healthy --> Offline: first failure at threshold one
    Unreachable --> Offline: threshold
    Unreachable --> Healthy: success
    Offline --> Healthy: success
```

### Crate and storage boundaries

```mermaid
flowchart TB
    Services[meshdrive-coordinator] --> PayloadTransport
    PayloadTransport --> LocalAdapter --> Store[meshdrive-storage]
    PayloadTransport --> RemoteAdapter --> Protocol[meshdrive-protocol]
    Protocol --> Node[meshdrive-node] --> Store
    Store --> Core[meshdrive-core]
```

The crates live under `crates/`. Tokio and Axum handle HTTP, SQLx manages SQLite and Reqwest connects to nodes. See [ADR 0014](docs/adr/0014-remote-storage.md) and the [Phase 4 report](docs/phases/phase-04-report.md).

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

## Implemented Coordinator Endpoints
- Admin-only `GET /api/v1/cluster`, `GET /api/v1/nodes`, `POST /api/v1/nodes` and `GET /api/v1/nodes/{id}`

- `GET /health` and `GET /ready` (public liveness and readiness probes)
- `POST /api/v1/files` (streaming upload with `X-File-Name`, optional `Idempotency-Key`, `X-Expected-Size`, `X-Expected-Digest`)
- `GET /api/v1/files` and `GET /api/v1/files/{id}` (paginated listing, search, and bounded manifest inspection)
- `GET /api/v1/files/{id}/download` (verified streaming download with `X-MeshDrive-File-Digest`)
- `PATCH /api/v1/files/{id}` and `DELETE /api/v1/files/{id}` (logical rename and idempotent logical delete)
- `POST /api/v1/files/{id}/verify` (server-side chunk and whole-file integrity scrub)
- `GET /api/v1/transfers` and `GET /api/v1/transfers/{id}` (upload operation status)

## Future architecture (Phases 5–13)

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

Use an isolated network and synchronize the host clocks. A poll rejects observations older than `health_stale_after_secs` or more than one second in the future. Issue a separate random token for each node. The admin controls where enrollment sends a credential, so verify the endpoint before enrollment. The generated configs and credential files must remain private. The distributed smoke tests use three processes or containers on one host, which share a disk failure domain.


- MeshDrive stores unencrypted `MDDEV01\0` development payloads on one node or the local development store (effective replication factor is `1`, so there is no node-loss redundancy yet).
- The coordinator binds to loopback (`127.0.0.1`) by default and requires `development_mode = true`.
- Physical garbage collection is disabled; logically deleted files retain their physical chunks on disk.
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
