# MeshDrive Documentation Index

[Fedora installation](deployment/install.md) · [Connect two computers](deployment/onboarding.md) · [ADR 0021](adr/0021-device-onboarding.md) · [Phase 9.4 report](phases/phase-09.4-report.md)

[Manual setup for two laptops](deployment/two-laptops.md) · [Private LAN operator guide](deployment/private-lan.md) · [ADR 0020](adr/0020-private-lan.md) · [Phase 9.3 report](phases/phase-09.3-report.md)

[Phase 9.2 console report](phases/phase-09.2-report.md) · [Phase 9.1 report](phases/phase-09.1-report.md) · [Browser decision and sessions](adr/0019-browser-console.md) · [Console design](interfaces/web-ui-design.md) · [API and transfers](api/browser.md) · [Run the console](development/web.md)

[Phase 8.3 defensive engineering assessment](phases/phase-08.3-report.md) · [Outstanding recommendations](roadmap.md#3-phase-83-follow-up)

[Phase 8.2 dependency and CI review](phases/phase-08.2-report.md) · [Phase 8.1 database corrections](phases/phase-08.1-report.md)

[CLI reference](cli/commands.md) · [API coverage](cli/api.md) · [Client architecture](architecture/client.md) · [ADR 0018](adr/0018-client.md) · [Phase 8 report](phases/phase-08-report.md)

[Recovery operations](architecture/recovery-repair.md) · [ADR 0017](adr/0017-automatic-recovery.md) · [Phase 7 report](phases/phase-07-report.md)

[Secure operation](security/secure-cluster.md) · [ADR 0016](adr/0016-authenticated-storage.md) · [Phase 6 evidence](phases/phase-06-report.md)

[Phase 5 report](phases/phase-05-report.md) · [Replication decision](adr/0015-replication.md) · [Phase 4 verification](phases/phase-04-report.md) · [Remote storage decision](adr/0014-remote-storage.md) · [Cluster setup](deployment/deployment-model.md)

## Product & Roadmap
- [Product Requirements & MVP Scope](product/requirements.md)
- [Implementation Roadmap & Known Limitations](roadmap.md)

## Architecture
- [System Architecture Overview](architecture/overview.md)
- [Domain Model](architecture/domain-model.md)
- [Metadata Database Design (SQLite)](architecture/metadata-model.md)
- [Storage Format & Encryption](architecture/storage-format.md)
- [Upload Pipeline & Concurrent Deduplication](architecture/upload-pipeline.md)
- [Download Pipeline](architecture/download-pipeline.md)
- [Replication, Placement & Capacity Accounting](architecture/replication-placement.md)
- [Node Lifecycle, Repair & Safe GC](architecture/recovery-repair.md)
- [Consistency, Durability & Availability Model](architecture/consistency-durability.md)
- [Formal System Invariants](architecture/invariants.md)
- [Failure Model & Matrix](architecture/failure-model.md)

## APIs, Security & Interfaces
- [Client REST API (`/api/v1/`)](api/client-api.md)
- [Internal Node Protocol (`/internal/v1/`)](api/node-protocol.md)
- [Security Architecture & Threat Model](security/threat-model.md)
- [CLI Design (`meshdrive`)](interfaces/cli-design.md)
- [Web UI Design & Feature Parity](interfaces/web-ui-design.md)

## Development, Deployment & Testing
- [Environment & Phase 1 Setup Plan](development/environment.md)
- [Repository & Cargo Workspace Architecture](development/repository-structure.md)
- [Technology Stack & Workflow](development/technology-stack.md)
- [Deployment Architecture](deployment/deployment-model.md)
- [Testing & Benchmarking Strategy](testing/test-strategy.md)

## Architectural Decision Records (ADRs)
- [ADR-0001: Rust & 7-Crate Workspace](adr/0001-rust-and-workspace-structure.md)
- [ADR-0002: Centralized Coordinator, SQLite & Singleton Lock](adr/0002-centralized-coordinator-and-sqlite.md)
- [ADR-0003: Shared Versioned API & Auth Boundaries](adr/0003-shared-api-for-cli-and-ui.md)
- [ADR-0004: Fixed-Size Chunking & Immutable Generations](adr/0004-fixed-size-chunking-and-generations.md)
- [ADR-0005: Replication (RF=2) Before Erasure Coding](adr/0005-replication-before-erasure-coding.md)
- [ADR-0006: Authenticated Chunk Encryption (XChaCha20-Poly1305)](adr/0006-authenticated-chunk-encryption.md)
- [ADR-0007: HTTP Internal Node Protocol](adr/0007-http-node-protocol.md)
- [ADR-0008: Crash Consistency & Capacity Reservations](adr/0008-crash-consistency-and-capacity-reservations.md)
- [ADR-0009: Logical Deletion & Generation-Aware Safe GC](adr/0009-generation-aware-safe-gc.md)
- [ADR-0010: Phase 1 Architectural Corrections](adr/0010-phase-01-architecture-corrections.md)
- [ADR-0011: Phase 2 Local Storage Engine & Development Format](adr/0011-phase-02-local-storage-engine.md)
- [ADR-0012: Phase 3 Coordinator, SQLx & Singleton Lock](adr/0012-phase-03-coordinator-metadata.md)
- [ADR-0013: Phase 3.1 Coordinator Hardening & Storage Transport](adr/0013-phase-03.1-coordinator-hardening.md)
- [ADR 0014 Remote storage](adr/0014-remote-storage.md)

## Phase Reports
- [Phase 0 Completion Report](phases/phase-00-report.md)
- [Phase 1 Completion Report](phases/phase-01-report.md)
- [Phase 2 Completion Report](phases/phase-02-report.md)
- [Phase 3 Completion Report](phases/phase-03-report.md)
- [Phase 3.1 Hardening Report](phases/phase-03.1-report.md)
- [Phase 4 audit](phases/phase-04-report.md)
