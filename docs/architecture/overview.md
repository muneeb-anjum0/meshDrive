# System Architecture Overview

## Phase 8 implementation

The [Rust client and CLI](client.md) access the secure coordinator through its versioned HTTP API. The optional [Phase 9 console](../interfaces/web-ui-design.md) uses session-protected routes on the same HTTPS listener.

## Phase 7 implementation

The secure serving driver owns repair and scrub futures. Both reuse authenticated transport and the placement ledger. See [recovery](../architecture/recovery-repair.md).

The coordinator alone holds the data key. Nodes receive opaque MDCH envelopes over TLS 1.3. See [secure operation](../security/secure-cluster.md).

The coordinator proxies all bytes. Each node owns its locked storage root and a separate state directory. SQLite remains private to the coordinator.

```mermaid
flowchart LR
    Client -->|TLS and admin bearer| Coordinator
    Coordinator --> SQLite[(SQLite WAL)]
    Coordinator -->|TLS and sealed generation X| A[Node A]
    Coordinator -->|TLS and sealed generation X| B[Node B]
    Coordinator -->|TLS and other sealed chunks| C[Node C]
```

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Future design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. High-Level Topology

MeshDrive uses a **centralized coordinator** with **independent storage nodes**. The CLI uses `/api/v1/` with a bearer token. The console uses `/browser/` with a session. Both reach the same coordinator handlers.

```mermaid
flowchart TB
    CLI["Rust CLI (meshdrive)"]
    WEB["React Web UI"]

    CLI -->|"/api/v1/ (Bearer)"| API
    WEB -->|"/browser/ (Session and origin checks)"| API

    subgraph COORD["MeshDrive Coordinator Process"]
        API["Versioned REST API (Axum)"]
        AUTH["Authentication & Session"]
        APP["Application Services"]
        STORE["Storage Orchestration"]
        CRYPTO["Cryptographic Services"]
        PLACE["Placement Engine"]
        REPAIR["Repair Engine"]
        HEALTH["Health Manager"]
        META["Metadata Repository (SQLx)"]

        API --> AUTH
        AUTH --> APP
        APP --> STORE
        APP --> META
        STORE --> CRYPTO
        STORE --> PLACE
        STORE --> META
        REPAIR --> STORE
        REPAIR --> META
        HEALTH --> META
    end

    META --> DB[("SQLite (WAL)")]

    STORE -->|"/internal/v1/ (Node Token)"| N1["Storage Node A"]
    STORE -->|"/internal/v1/ (Node Token)"| N2["Storage Node B"]
    STORE -->|"/internal/v1/ (Node Token)"| N3["Storage Node C"]

    HEALTH --> N1
    HEALTH --> N2
    HEALTH --> N3

    N1 --> V1[("Volume A")]
    N2 --> V2[("Volume B")]
    N3 --> V3[("Volume C")]
```

---

## 2. Control Plane vs. Data Plane

In the MVP, the Coordinator participates in **both** the control plane (metadata, placement, health, repair scheduling) and the data plane (streaming upload/download bytes, chunking, hashing, encryption/decryption).

### Architectural Consequences (Accepted MVP Trade-Offs)
1. **Coordinator CPU:** All BLAKE3 hashing and XChaCha20-Poly1305 encryption/decryption execute on the coordinator host.
2. **Coordinator Network Throughput:** Every uploaded byte traverses the network twice (Client → Coordinator → `RF` Nodes), and every downloaded byte traverses twice (Node → Coordinator → Client).
3. **Coordinator Memory:** Bounded via fixed-size streaming buffers (4 MiB chunk size) and explicit concurrency semaphores.
4. **Availability Dependency:** If the coordinator process is down, no reads, writes, or repairs can occur.
5. **Metadata & Key Dependency:** Losing the SQLite database or the master encryption key renders distributed chunks unrecoverable.

---

## 3. Component Contracts

| Component | Responsibilities | Inputs / Outputs | Owned State | Must NOT Own |
|---|---|---|---|---|
| **Versioned REST API** | HTTP routing, request validation, body limits, auth extraction, OpenAPI schema, structured error mapping | HTTP requests → JSON responses / byte streams | Request IDs, HTTP timeouts | Business logic, SQL queries, crypto keys |
| **Authentication** | Validate CLI tokens, browser `HttpOnly` sessions + CSRF, rate-limit login | Credentials/tokens → `AdminPrincipal` | Session table / token hashes | Storage placement, chunk data |
| **Application Services** | Coordinate upload, download, file CRUD, node enrollment, verify, maintenance workflows | Validated DTOs → Domain results | Ephemeral operation context | Raw SQLite internals, raw disk paths |
| **Storage Orchestration** | Bounded chunk streaming, deduplication coordination, parallel replica fan-out/fan-in | Byte streams → Committed manifests / verified streams | Bounded chunk buffers, transfer state | Direct disk persistence |
| **Cryptographic Services** | Master key loading (`zeroize`), XChaCha20-Poly1305 envelope seal/open, CSPRNG nonces | Plaintext + AAD → Encrypted envelope (and reverse) | Master key in memory | Network I/O, metadata persistence |
| **Placement Engine** | Filter eligible healthy/non-draining nodes, deterministic capacity-aware selection | Chunk size, RF, excluded nodes → Ordered node list | Reads capacity reservations | Remote HTTP calls |
| **Repair Engine** | Bounded background worker: detect under-replicated/corrupt chunks, copy valid replica to new node | Repair jobs → Updated replica metadata | Repair queue semaphore | Foreground upload/download paths |
| **Health Manager** | Periodic bounded polling of node `/health` and `/capacity`, grace-period state transitions | Node endpoints → `node_health` updates | Polling timers, backoff state | Destructive node deletion |
| **Metadata Repository** | Parameterized SQLite queries, short ACID transactions, migrations | Domain commands → Persisted rows | SQLite database (WAL) | Long-lived network I/O inside transactions |
| **Storage Node Daemon** | Serve `/internal/v1/` API, atomic temp-write + fsync + rename, local quota enforcement, local scrub | Encrypted chunk bytes → Immutable disk files | Local chunk directory, node identity | Plaintext keys, filenames, manifests |
| **CLI (`meshdrive`)** | Parse args (Clap), manage local config/token, atomic temp-file download, JSON/table output | User commands → `/api/v1/` HTTP calls | Local `~/.config/meshdrive/` | Direct SQLite or node access |
| **Web UI (React/TS)** | Render cluster state, file browser, transfer stages, node/repair controls | User actions → `/browser/` HTTP calls | UI view state only | Placement, crypto, or fake metrics |

---

## 4. Trust Boundaries

1. **Client ↔ Coordinator:** Untrusted network input; authenticated via admin token or `HttpOnly` session + CSRF. Input sizes, filenames, and path-like strings are strictly validated.
2. **Coordinator ↔ Storage Node:** Authenticated via per-node bearer credentials over private network / TLS. Storage nodes are **untrusted with plaintext** (they only see opaque encrypted envelopes and `chunk_generation_id`s) and **partially trusted for availability** (coordinator always verifies payload digest + AEAD tag on read).
3. **Storage Node ↔ Local Filesystem:** Dedicated storage root directory; rejects path traversal and symlink escapes; enforces configured capacity quota independently.
