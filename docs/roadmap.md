# MeshDrive Implementation Roadmap & Known Limitations

[CLI reference](cli/commands.md) · [API coverage](cli/api.md) · [Client architecture](architecture/client.md) · [ADR 0018](adr/0018-client.md) · [Phase 8 report](phases/phase-08-report.md)

[Recovery operations](architecture/recovery-repair.md) · [ADR 0017](adr/0017-automatic-recovery.md) · [Phase 7 report](phases/phase-07-report.md)

[Secure operation](security/secure-cluster.md) · [ADR 0016](adr/0016-authenticated-storage.md) · [Phase 6 evidence](phases/phase-06-report.md)

[Phase 5 report](phases/phase-05-report.md) · [Replication decision](adr/0015-replication.md) · [Phase 4 verification](phases/phase-04-report.md) · [Remote storage decision](adr/0014-remote-storage.md) · [Cluster setup](deployment/deployment-model.md)

## 1. Fourteen-Phase Roadmap

| Phase | Status | Objective | Prerequisites | Key Deliverables | Acceptance Gate |
|---|---|---|---|---|---|
| **0** | **Done** | Architecture & specifications | Spec review | Architecture, DB, crypto, API, UI/CLI, ADRs, failure matrix | 30 Phase-0 criteria met |
| **1** | **Done** | Repo & Rust foundation | Rustup installed | Cargo workspace, lints, `rust-toolchain.toml`, logging, CI | `fmt`, `clippy`, `test` pass |
| **2** | **Done** | Local chunk storage engine | Phase 1 | Streaming 4 MiB chunker, BLAKE3, atomic `hard_link` store, manifests | Exact reconstruction, tamper detected |
| **3** | **Done** | Coordinator & durable metadata | Phase 2 | SQLite WAL + migrations, `flock`, auth, `/api/v1/`, restart recovery | Metadata survives restart; constraints hold |
| **3.1** | **Done** | Coordinator hardening | Phase 3 | Lifecycle guards and transport abstraction | Cancellation and shutdown regression tests |
| **4** | **Done** | Distributed storage nodes | Phase 3, Docker | `meshdrive-node` daemon, `/internal/v1/`, health poller, 3-node Compose | Remote write/read works; auth enforced |
| **5** | **Done** | Replication & placement | Phase 4 | `RF=2` placement, capacity reservations, dedup+RF check, `507` handling | No duplicate nodes; no silent RF downgrade |
| **6** | **Done** | Encryption & data protection | Phase 5 | XChaCha20-Poly1305 v1 envelope, `master.key`, `zeroize`, secret redaction | Nodes store ciphertext; tamper rejected |
| **7** | **Done** | Recovery, repair & reconciliation | Phase 6 | Grace periods, repair jobs, node drain, metadata-only orphan classification | Survives 1-node loss; repair restores RF |
| **8** | **Done** | CLI and reusable Rust SDK | Phase 7 | Full `meshdrive` Clap CLI, `--json`, progress, atomic download | All API ops work; no partial downloads |
| **9** | Planned | Complete Web UI | Phase 8, Node | React/TS/Tailwind SPA, OpenAPI typegen, all 7 views, Vitest/Playwright | CLI/UI parity verified; real metrics |
| **10** | Planned | Hardening & observability | Phase 8, 9 | Metrics, backup/restore (`sqlite3 .backup` + key), graceful shutdown | Backup/restore tested; accurate accounting |
| **11** | Planned | Chaos & security verification | Phase 10 | Fault injection, concurrency races, security tests, failure matrix audit | All documented guarantees verified |
| **12** | Planned | Benchmarking & optimization | Phase 11 | Criterion + workload harness, baseline & optimization report | Reproducible measurements published |
| **13** | Planned | Packaging & MVP release | Phase 12 | Release binaries, Docker images, user/ops/security guides, demo script | Clean-clone reproducible 3-node MVP |

---

## 2. Target MVP limitations

Phase 7 includes verified replica repair and drain validation. Physical garbage collection remains deferred. These constraints describe the eventual MVP.

1. **Single Coordinator SPOF:** Coordinator downtime halts reads/writes; HA/Raft is post-MVP.
2. **Data-Plane Bottleneck:** All upload/download bytes stream through the coordinator for encryption/decryption.
3. **Metadata & Key Dependency:** Losing SQLite DB or `master.key` without backups permanently loses access to stored chunks.
4. **Not Zero-Knowledge:** Coordinator processes plaintext and stores `PlaintextDigest` in SQLite (revealing chunk equality).
5. **Single-Admin Auth:** No multi-tenancy, per-user quotas, or public sharing links in MVP.
6. **Conservative GC:** Physical reclamation is manual/explicit in MVP (`maintenance gc --dry-run/--execute`) rather than aggressive automatic deletion.
7. **Local Docker Simulation:** Multi-container tests on one disk do not protect against physical host/disk failure.
