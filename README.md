# MeshDrive

## Private storage pool

Start with the [Fedora installation guide](docs/deployment/install.md) and [connect two computers](docs/deployment/onboarding.md). A runs the coordinator and local web console. Run a storage node on each contributing laptop, including A for a two-computer RF2 pool. The helper builds from source, creates private configuration and installs user services.

On A, from the repository root after installing prerequisites:

```bash
python3 deploy/setup.py install coordinator
python3 deploy/setup.py init
python3 deploy/setup.py start coordinator
```

On each storage computer:

```bash
python3 deploy/setup.py install node
python3 deploy/setup.py request
```

Choose an empty directory, decimal GB quota, physical domain and reserved address. Follow the [authorization steps](docs/deployment/onboarding.md#authorize-on-a) to exchange the request and response privately, verify fingerprints and start the node. On A use [the console](https://127.0.0.1:9443/console/) to approve the public fields in **Add device**. Check the actual quota, health and placement before uploading. The administrator API stays on loopback. The coordinator connects to explicitly allowed private IPv4 endpoints using TLS.

See [installation and service diagrams](docs/deployment/install.md), [pool architecture](docs/deployment/private-lan.md), [manual provisioning](docs/deployment/two-laptops.md) and the [Phase 9.4 report](docs/phases/phase-09.4-report.md). Seven native logical nodes passed local onboarding. Physical acceptance remains pending. This is a development installation. Native Windows, Android and iOS are unsupported.

Seven laptops at 300 GB each contribute 2.1 TB of raw quota. Two copies per chunk give a theoretical 1.05 TB before overhead. The dashboard separates quota, eligible space, observed payloads and logical file size. Distinct node IDs can share hardware. Assign honest failure-domain labels and verify placement. Sleep, insufficient free space and an unavailable coordinator can prevent access or writes.

The native LAN path is implemented. Two-computer acceptance is pending. After a locked debug build, `python3 deploy/demo.py --lan` tests seven private endpoints in containers on one host. Existing loopback, local development and Compose demonstrations remain available. Windows native deployment, automatic pairing and public access are outside the supported setup. See the [Phase 9.3 report](docs/phases/phase-09.3-report.md).

MeshDrive pools storage from independent Rust daemons behind a single coordinator API. The coordinator remembers which nodes hold each immutable chunk, so clients need only a filename and a file ID. The coordinator encrypts each new chunk generation once and places identical ciphertext on distinct storage nodes. Clients and nodes use TLS 1.3 with separate bearer credentials. The coordinator sees plaintext and keeps filenames, lengths and BLAKE3 digests in SQLite.

## Web console

The optional [web console](docs/development/web.md) runs at `/console/` on the coordinator's HTTPS listener. After sign-in, inspect the cluster, manage files and nodes, review uploads and evaluate replica protection. Activity combines snapshots and Settings shows read-only deployment details. Browser downloads verify BLAKE3 up to 64 MiB. Use the CLI for larger files or atomic publication. See the [Phase 9.2 verification report](docs/phases/phase-09.2-report.md). See the [session design](docs/adr/0019-browser-console.md) before enabling the console.

## Using the CLI

Build the daemons and install the command from the repository root on Linux. This example creates a new secure Compose lab and an isolated CLI profile. It needs Docker Compose, Python 3, OpenSSL 3 and the Rust toolchain pinned in this repo.

```bash
set -e
cargo build --workspace --locked
cargo install --locked --path crates/meshdrive-cli
lab="$HOME/meshdrive-lab"
python3 deploy/demo.py --cluster "$lab"
export MESHDRIVE_PROFILE=lab
port=$(sed -n 's/^PORT=//p' "$lab/.env")
meshdrive init --endpoint "https://127.0.0.1:$port" --ca-cert "$lab/ca.pem"
meshdrive login --token-file "$lab/c/state/admin.token"
meshdrive doctor
meshdrive status
```

The lab creates a private CA and an administrator credential. On a separate client machine, obtain the public CA certificate and administrator access through a trusted channel. Interactive `meshdrive login` hides input. The client never needs the master key.

```bash
printf 'MeshDrive example\n' > "$lab/example.txt"
meshdrive upload "$lab/example.txt" --replicas 2 --json > "$lab/result.json"
id=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["file_id"])' "$lab/result.json")
meshdrive ls
meshdrive search example
meshdrive inspect "$id" --manifest
meshdrive download "$id" --output "$lab/restored.txt"
cmp "$lab/example.txt" "$lab/restored.txt"
meshdrive verify "$id"
meshdrive rename "$id" "notes from the lab.txt"
meshdrive nodes list
meshdrive repairs list
meshdrive transfers list
```

Use `meshdrive nodes inspect NODE_ID` for the latest health and quota observations. Before retiring a node, request `meshdrive nodes drain NODE_ID`, monitor `meshdrive nodes drain-status NODE_ID` and review any blocked jobs with `meshdrive repairs inspect JOB_ID`. Retirement requires confirmation and a fresh coordinator safety check. `meshdrive rm "$id"` removes a logical reference after confirmation. It leaves physical payloads in place.

A successful upload returns a committed ID. A lost response leaves the result uncertain. Check transfer history before repeating the upload. Downloads verify length and BLAKE3 before atomic publication. An existing file is protected unless you specify `--overwrite`. See the [CLI guide](docs/cli/commands.md), [JSON round trip](deploy/cli_roundtrip.py), [SDK and CLI diagrams](docs/architecture/client.md) and [Phase 8 report](docs/phases/phase-08-report.md).

## Encryption and keys

Secure remote mode uses XChaCha20-Poly1305 with one random 32-byte cluster key and a fresh 24-byte nonce per new generation. The authenticated data binds both chunk IDs, the expected plaintext digest, size and format. A duplicate must match an authenticated existing copy. Extending its replication factor copies those bytes unchanged. Every encrypted copy costs 52 extra bytes.

The lab commands below provision everything automatically. For manual provisioning, create a private directory outside the checkout as the coordinator user and run this once for a **new cluster**.

```bash
install -d -m 700 "$HOME/.meshdrive"
target/debug/meshdrive-coordinator init-key "$HOME/.meshdrive/master.key"
```

Set `master_key_file` to that path. Keep a protected offline backup separate from the database backup. A replacement key cannot recover existing data. Read the [key, TLS and restore instructions](docs/security/secure-cluster.md) before storing files.

## Other ways to run a cluster

Skip persistent provisioning if you already created the lab above.

Use Linux, Rust 1.100.1, a C toolchain OpenSSL 3 and Python 3.11+. Compose additionally uses Docker Compose v2 or later, GNU strip and ldd. Run from the checkout as a regular user.

```bash
cargo build --workspace --locked
python3 deploy/demo.py
python3 deploy/demo.py --docker
python3 deploy/demo.py --cluster "$HOME/meshdrive-lab"
```

The native and Docker smoke tests each create three nodes and a coordinator, verify a 9 MiB transfer, restart all four, check deduplication and stop an owner. They compare the two physical copies of each generation, download during the outage and reject a fresh RF3 upload with only two nodes available. Use `--rf1` to run the historical single-copy scenario. They remove their temporary clusters. The last command provisions a **new** persistent Compose directory and leaves it running. See [deployment](docs/deployment/deployment-model.md) for startup and cleanup.

The script generates a private CA and seven-day service certificates with matching IP or DNS names. Keep the CA signing key outside service mounts. From the persistent directory, upload and retrieve a file with curl. This example passes the admin header through stdin to keep it out of process arguments.

```bash
cd "$HOME/meshdrive-lab"
base="https://127.0.0.1:$(sed -n 's/^PORT=//p' .env)/api/v1"
mesh_request() {
  python3 -c 'from pathlib import Path; print("Authorization: Bearer", Path("c/state/admin.token").read_text().strip())' |
    curl --cacert ca.pem --fail --silent --show-error --header @- "$@"
}
mesh_request "$base/cluster"
printf 'MeshDrive test\n' > sample.txt
mesh_request -H 'X-File-Name: sample.txt' --data-binary @sample.txt "$base/files" > result.json
id=$(python3 -c 'import json; print(json.load(open("result.json"))["file_id"])')
mesh_request "$base/files/$id/download" -o restored.txt && cmp sample.txt restored.txt
```

To exercise failover in that cluster, stop one service and verify the same file. The automated demos deliberately stop a known owner.

```bash
docker compose stop node1
mesh_request "$base/files/$id/download" -o outage.txt && cmp sample.txt outage.txt
mesh_request -X POST "$base/files/$id/verify"
mesh_request "$base/cluster"
docker compose start node1
```

## Automatic recovery

A successful download during an outage only tells you that one copy was readable. In an encrypted cluster the coordinator also looks for generations that need replacements. It waits five minutes by default for a failed node to return. A confirmed missing or corrupt copy can trigger work sooner. A background scrubber checks stored chunks even when nobody is downloading them.

The repair worker authenticates a complete recorded source, reserves capacity on an eligible node and copies the original encrypted bytes. It checks the destination again before confirming the replacement. When a node comes back, MeshDrive checks its copies and keeps any extras.

Run the short recovery scenario from the checkout after building. It uses a three-second outage grace period, a small chunk size and disposable storage.

```bash
python3 deploy/demo.py --recovery
python3 deploy/demo.py --docker --recovery
```

Each run stops an owner, checks downloads, compares physical ciphertext and damages a separate copy. It lowers the spare node's actual quota to show a blocked job, restores capacity and checks that repair resumes. It also tests missing data, drain cancellation, coordinator restart and retirement.

In the persistent lab, use the `mesh_request` helper above to inspect recovery. Use a registered UUID for `node_id`.

```bash
mesh_request "$base/nodes"
mesh_request "$base/repairs?limit=20"
mesh_request "$base/repairs?state=BLOCKED"
mesh_request "$base/cluster"
```

To take a node out of service, keep it running while it drains. Start a drain with `mesh_request -X POST "$base/nodes/$node_id/drain"`. Check progress with `mesh_request "$base/nodes/$node_id/drain"`. Cancel with `-X DELETE` on that endpoint or, once `safe_to_retire` is true, explicitly request `-X POST` on `"$base/nodes/$node_id/retire"`. Retirement rechecks protection and removes the node from future reads and writes. Its disk contents remain.

Repair needs the key, coordinator metadata, a valid source and another eligible destination. A node that already holds damaged immutable bytes cannot be used to overwrite them. See [recovery policy and limits](docs/architecture/recovery-repair.md), [API fields](docs/api/client-api.md) and [Phase 7 evidence](docs/phases/phase-07-report.md).

## Replication and placement

Remote uploads default to two copies per chunk. Set `default_replication_factor` in coordinator TOML or send `X-Replication-Factor: 3` for a specific upload. Remote RF ranges from 1 to 5. Local mode and historical single-copy files retain RF1. Existing replicated files keep their recorded RF. An empty file requires no placement.

The coordinator chooses fresh healthy active nodes with room for the entire encoded chunk. It prefers a new known failure domain, then more remaining capacity, then the lowest node ID. A SQLite transaction reserves space before parallel writes. Nodes still enforce their own quotas. An uncertain write stays charged. Each new manifest requires enough distinct verified copies or the upload fails.

An upload can reuse checked copies or extend an existing generation with matching bytes. Shared generations inherit the highest requirement among live files. A read tries recorded copies in order and verifies each whole chunk before streaming. Discard incomplete downloads. The coordinator checks the whole-file digest before sending the final frame.

## Current architecture

```mermaid
flowchart LR
    CLI[meshdrive] --> Client[meshdrive-client]
    Client -->|TLS and admin bearer| Coordinator
    Coordinator --> SQLite[(SQLite WAL)]
    Coordinator --> Maintenance[Scrub and repair workers]
    Maintenance --> SQLite
    Maintenance -->|Authenticated copy over TLS| B
    Coordinator -->|TLS and sealed generation X| A[Node A]
    Coordinator -->|TLS and sealed generation X| B[Node B]
    Coordinator -->|TLS and other sealed chunks| C[Node C]
```

### Upload

```mermaid
sequenceDiagram
    Client->>Coordinator: Stream file with optional RF
    loop Each chunk
        Coordinator->>SQLite: Resolve digest or claim generation
        opt New generation
            Coordinator->>Coordinator: Seal once with fresh nonce
        end
        opt Active generation
            Coordinator->>Nodes: GET recorded copies until sufficient
            Coordinator->>SQLite: Record checks after AEAD and content verification
        end
        opt Additional copies needed
            Coordinator->>SQLite: Reserve distinct destinations atomically
            Coordinator->>Nodes: Parallel PUT of identical envelope
            Nodes-->>Coordinator: Receipt or verification after ambiguity
            Coordinator->>SQLite: Fence outcomes and activate new generation
        end
    end
    Coordinator->>SQLite: Recheck evidence and commit manifest together
    Coordinator-->>Client: File ID after commit
```

### Download

```mermaid
flowchart TD
    Manifest --> Next{Another recorded owner?}
    Next -->|Yes| GET[Fetch a complete bounded response]
    GET --> Valid{Owner, length and digest valid?}
    Valid -->|No| Next
    Valid -->|Yes| Decode{AEAD and plaintext valid?}
    Decode -->|No| Next
    Decode -->|Yes| Last{Last chunk?}
    Last -->|No| Stream[Send verified chunk]
    Stream --> Next
    Last -->|Yes| Whole{File size and digest valid?}
    Whole -->|Yes| Finish[Release final frame]
    Whole -->|No| Fail[Abort transfer]
    Next -->|No| Fail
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
    CLI[meshdrive-cli] --> SDK[meshdrive-client] --> Protocol
    SDK -->|HTTPS| Services[meshdrive-coordinator] --> PayloadTransport
    PayloadTransport -->|Development only| LocalAdapter --> Store[meshdrive-storage]
    PayloadTransport --> RemoteAdapter --> Protocol[meshdrive-protocol]
    Protocol --> Node[meshdrive-node] --> Store
    Store --> Core[meshdrive-core]
```

The crates live under `crates/`. Tokio and Axum handle HTTP, SQLx manages SQLite and Reqwest connects to nodes. See [replication and capacity](docs/architecture/replication-placement.md), [Phase 5 evidence](docs/phases/phase-05-report.md), [ADR 0014](docs/adr/0014-remote-storage.md) and the [Phase 4 report](docs/phases/phase-04-report.md).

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

After the workspace build, run the additional client checks from the repository root.

```bash
python3 deploy/test_cli.py
python3 deploy/demo.py --cli
python3 deploy/demo.py --cli --docker
```

The last two runs provision disposable secure clusters, exercise the installed protocol through `target/debug/meshdrive` and compare bytes across an outage and coordinator restart. Source lives under `crates/`. The `deploy/` directory holds Compose and executable scenarios, `docs/` holds API contracts, engineering decisions and verification reports.

## Implemented Coordinator Endpoints

- Secure admin recovery routes under `/api/v1` include `/repairs`, `/repairs/{id}`, `/orphans`, `/generations/{id}/protection` and the node drain and retirement endpoints.
- Admin-only `GET /api/v1/cluster`, `GET /api/v1/nodes`, `POST /api/v1/nodes` and `GET /api/v1/nodes/{id}`

- `GET /health` and `GET /ready` (public liveness and readiness probes)
- `POST /api/v1/files` (streaming upload with `X-File-Name` or `X-File-Name-Hex`, optional `Idempotency-Key`, `X-Expected-Size`, `X-Expected-Digest`)
- `GET /api/v1/files` and `GET /api/v1/files/{id}` (paginated listing, search, and bounded manifest inspection)
- `GET /api/v1/files/{id}/download` (verified streaming download with `X-MeshDrive-File-Digest`)
- `PATCH /api/v1/files/{id}` and `DELETE /api/v1/files/{id}` (logical rename and idempotent logical delete)
- `POST /api/v1/files/{id}/verify` (server-side chunk and whole-file integrity scrub)
- `GET /api/v1/transfers` and `GET /api/v1/transfers/{id}` (upload operation status)

## Roadmap

Phases 0 through 8 cover the design, local engine, coordinator, authenticated nodes, replication, encryption, automated recovery, the CLI and the reusable Rust SDK. Phase 9 adds the browser foundation and management workflows. Hardening, failure tests, benchmarking and packaging follow.

## Future architecture (Phases 9–13)

```mermaid
flowchart TB
    CLI["Rust CLI (meshdrive)"]
    WEB["React Web UI"]

    CLI -->|"/api/v1/ (Bearer)"| COORD
    WEB -->|"/browser/ (Cookie + origin checks)"| COORD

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


- Only explicit `development_mode = true` supports plaintext HTTP and `MDDEV01`. Run `python3 deploy/demo.py --legacy` or add `--docker` for old RF2 tests. Use disposable data on an isolated host. RF1 has no redundancy. Migrate by verified export and re-upload into a separate secure cluster.
- File equality, sizes and access patterns can leak. An administrator with coordinator access can recover plaintext. A malicious node can withhold or discard replicas.
- Deletion is logical. There is no automatic physical collection, key rotation or coordinator failover.

## Docs

- [Phase 6 verification](docs/phases/phase-06-report.md) and [security decision](docs/adr/0016-authenticated-storage.md)

- [Documentation Index](docs/index.md)
- [Product Requirements & MVP Scope](docs/product/requirements.md)
- [Architecture Overview](docs/architecture/overview.md) and [System Invariants](docs/architecture/invariants.md)
- [Metadata Model](docs/architecture/metadata-model.md) and [Storage Format](docs/architecture/storage-format.md)
- [Client API](docs/api/client-api.md) and [Security Threat Model](docs/security/threat-model.md)
- [Roadmap](docs/roadmap.md), [Phase 3 Report](docs/phases/phase-03-report.md), and [Phase 3.1 Report](docs/phases/phase-03.1-report.md)

## Contributing

See [Environment Setup](docs/development/environment.md), [Workflow](docs/development/technology-stack.md), and [CONTRIBUTING.md](CONTRIBUTING.md).
