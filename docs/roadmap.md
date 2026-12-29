# MeshDrive Implementation Roadmap & Known Limitations

[CLI reference](cli/commands.md) · [API coverage](cli/api.md) · [Client architecture](architecture/client.md) · [ADR 0018](adr/0018-client.md) · [Phase 8 report](phases/phase-08-report.md)

[Recovery operations](architecture/recovery-repair.md) · [ADR 0017](adr/0017-automatic-recovery.md) · [Phase 7 report](phases/phase-07-report.md)

[Secure operation](security/secure-cluster.md) · [ADR 0016](adr/0016-authenticated-storage.md) · [Phase 6 evidence](phases/phase-06-report.md)

[Phase 5 report](phases/phase-05-report.md) · [Replication decision](adr/0015-replication.md) · [Phase 4 verification](phases/phase-04-report.md) · [Remote storage decision](adr/0014-remote-storage.md) · [Cluster setup](deployment/deployment-model.md)

## 1. Fourteen-Phase Roadmap

[Guided installation](deployment/install.md) targets Fedora. Native Windows still needs installation, persistence, service and networking validation. Android and iOS are excluded. Complete two-machine acceptance and confirm hosted CI before advancing to operational hardening. Multi-user sharing is a separate future design.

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
| **9** | Implemented locally | Complete web interface | Phase 8, Node | React, TypeScript, Vitest and Playwright | Real data and verified workflow parity |
| **9.1** | Implemented locally | [Browser foundation](phases/phase-09.1-report.md) | Phase 8.3 | Same-origin sessions, shell and real overview | Secure cluster browser tests |
| **9.2** | Implemented locally | [Web management console](phases/phase-09.2-report.md) | Phase 9.1 | Files, transfers, nodes, recovery and supported settings | Verify outcomes, confirmations and accessibility |
| **9.3** | Physical acceptance pending | [Private LAN and pooling](phases/phase-09.3-report.md) | Phase 9.2 | Native Fedora nodes, explicit addresses and capacity reporting | [Two independent machines](deployment/private-lan.md#physical-acceptance) |
| **9.4** | Implemented locally, hardware pending | [Guided setup and device approval](phases/phase-09.4-report.md) | Phase 9.3 | Guided installation, operator approval and identity binding | [Physical enrollment, outage and reboot](deployment/private-lan.md#physical-acceptance) |
| **10** | Planned | Operational hardening | Phase 9 | Backup and restoration, credentials, certificate lifecycle, maintenance and observability | Verify restoration, rotation and shutdown |
| **Future** | Unscheduled | Multi-user access | Separate design | Accounts, shared storage permissions and administration | Verify isolation and authority |
| **11** | Planned | Full-system, chaos and security verification | Phase 10 | Fault injection, concurrency races, security tests, failure matrix audit | All documented guarantees verified |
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
6. **Physical garbage collection:** Logical deletion leaves physical generations in place. Reclamation remains deferred pending separate lifecycle and recovery guarantees.
7. **Local Docker Simulation:** Multi-container tests on one disk do not protect against physical host/disk failure.

## 3. Phase 8.3 follow-up

The [Phase 8.3 assessment](phases/phase-08.3-report.md) is complete. It was a limited review of existing controls, not a comprehensive vulnerability audit. The [recommendation register](phases/phase-08.3-report.md#11-prioritized-recommendations) remains open. Priorities describe scheduling. Phase 9.1 establishes sessions and request checks under [ADR 0019](adr/0019-browser-console.md). Phase 9.2 implements the management screens. Before release, review the hosted run, test assistive technology and other browser engines, and reassess large-file streaming destinations. Keep the CLI path for atomic publication. Investigate the intermittent TCP corruption test and track the existing Chrono warning.

| Target | References | Outstanding work |
| --- | --- | --- |
| Phase 9 design | P1-01 through P1-03, P1-07 | Approve browser authentication, session expiry and invalidation, request protection and credential handling before privileged workflows. Document operator responsibilities and test the agreed protections. |
| Phase 9 implementation | P1-04 through P1-06 | Keep coordinator authorization authoritative. Test safe metadata rendering, administrative confirmations, transfer verification and uncertain outcomes. Explain logical deletion and browser publication limits. |
| Phase 10 operations | P2-01 through P2-04 | Rehearse coordinated backups, isolated restoration and offline key recovery. Monitor certificate expiry and document renewal, credential inventory, replacement and revocation. |
| Phase 10 maintenance | P2-05 and P2-06 | Plan Chrono replacement against historical timestamp fixtures. Verify and pin remaining CI actions to full commit SHAs and confirm hosted CI. |
| Phase 10 observability | P2-07 through P2-09 | Define structured operational events, health reporting, deployment baselines, metadata protections and measurable availability and recovery objectives. |
| Phase 11 verification | P2-10 through P2-14 | Verify independent hosts, restoration and restart, sustained concurrency, long-running recovery, browser authorization and authentication, and supported-platform procedures. |
| Phase 12 measurements | R10 | Measure sustained workloads and resource pressure against reproducible baselines. |
| Longer term | P3 | Revisit roles if scope expands, automated key management, safe physical collection and coordinator availability using operational evidence. |
