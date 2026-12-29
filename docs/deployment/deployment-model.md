# Deployment Architecture

## Private LAN reference

The [two-laptop installation](two-laptops.md) and [operator guide](private-lan.md) describe native Fedora nodes, a loopback coordinator and explicit TLS destinations. See [ADR 0020](../adr/0020-private-lan.md). The original Compose lab is a separate single-host deployment.

## Phase 8 implementation

Run `python3 deploy/demo.py --cli` or `python3 deploy/demo.py --cli --docker` after the workspace build. The CLI runs on the host in both cases. The Compose coordinator alone publishes its port. For persistent profiles see the [quick start](../../README.md).

## Phase 7 implementation

Use `python3 deploy/demo.py --recovery` or add `--docker` to exercise isolated recovery. For normal operation keep nodes online during draining. Allow spare capacity on distinct nodes. See [recovery](../architecture/recovery-repair.md).

Secure bootstrap requires OpenSSL 3. Follow the private CA, backup and key permissions guide below before using the generated directory. See [secure operation](../security/secure-cluster.md).

The generated coordinator sets `default_replication_factor = 2`. The nodes share the `same-host` failure domain. Use `--rf1` only to exercise single-copy development.

Run python3 deploy/demo.py --cluster "$HOME/meshdrive-lab" after building the workspace. The generator creates mode-restricted configs, verifier files, credentials and four independent bind mounts. Only the coordinator publishes a randomly chosen loopback port. The containers use the invoking UID and GID. The image build context contains the stripped host executable and its dynamic libraries. Rebuild on the target Linux architecture. The Cargo dependencies are locked, while glibc comes from the build host.

From the generated directory, use `docker compose config -q`, `docker compose stop` and `docker compose start`. Use `docker compose down --rmi local` to remove containers, networks and project images while preserving bind mounts. Recreate with `docker compose up --build -d`. Even down -v leaves these bind mounts intact. To permanently destroy a disposable lab after down, confirm the path and contents first, then use `cd "$HOME" && rm -ri -- meshdrive-lab`. Never delete a live node directory. Three containers on one disk share the risk of disk loss.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Local Development Cluster (3-Node Docker Compose)

```mermaid
flowchart TB
    subgraph HOST["Single Development Machine"]
        C["Coordinator Container (random loopback port)"]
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
