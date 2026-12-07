# Deployment Architecture

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Local Development Cluster (3-Node Docker Compose)

```mermaid
flowchart TB
    subgraph HOST["Single Development Machine"]
        C["Coordinator Container (:8080 -> localhost)"]
        M[("Coordinator SQLite Volume")]
        A["Node A Container"]
        B["Node B Container"]
        D["Node C Container"]
        VA[("Volume A")]
        VB[("Volume B")]
        VD[("Volume C")]

        C --> M
        C --> A
        C --> B
        C --> D
        A --> VA
        B --> VB
        D --> VD
    end
```

- **Isolation:** Each container has its own process lifecycle, `NodeId`, storage volume, capacity quota, and private Docker network endpoint.
- **Security:** Non-root container users, no privileged mode, no Docker socket mount, internal node ports not published to `0.0.0.0`.
- **Critical Limitation:** Multiple Docker volumes on **one host disk** simulate process/network failures and independent quotas, **not** physical disk or host failure.

---

## 2. Physical Multi-Machine Cluster

```mermaid
flowchart TB
    U["CLI / Browser"] -->|HTTPS| C["Coordinator Host"]
    C -->|HTTPS + Node Token| A["Machine A (Node A)"]
    C -->|HTTPS + Node Token| B["Machine B (Node B)"]
    C -->|HTTPS + Node Token| D["Machine C (Node C)"]
    A --> VA[("Disk A")]
    B --> VB[("Disk B")]
    D --> VD[("Disk C")]
```

- **Transport:** Requires TLS (e.g., reverse proxy or `rustls`) across LAN boundaries; never expose unencrypted HTTP endpoints to untrusted networks.
- **Core Code Identity:** Both topologies use the exact same binaries and storage logic; only TOML configuration (`endpoint_url`, TLS, quotas) differs.
