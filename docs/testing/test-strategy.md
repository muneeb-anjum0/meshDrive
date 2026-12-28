# Testing & Benchmarking Strategy

## Phase 9 console

Follow the [web procedure](../development/web.md) on a temporary secure cluster. The frontend job runs the existing locked install, static checks, Vitest, build and real Chromium integration. The [Phase 9.2 report](../phases/phase-09.2-report.md) records separate Edge and visual checks. Test contracts with invalid and incomplete records, interrupted streams and known digests. Exercise mutation outcomes through the UI and check the resulting coordinator state. Include lost acknowledgements, denied retirement, expiry and restart. Keep the anonymous screenshot fixture separate from integration. A screenshot alone cannot establish a successful write.

## Phase 8 implementation

After `cargo test --workspace --locked` and `cargo build --workspace --locked` run `python3 deploy/test_cli.py` for TLS failures, timeout, credential isolation, publication and signal tests. Then run `python3 deploy/demo.py --cli` and `python3 deploy/demo.py --cli --docker` to check real commits, recovery, retirement and shared content. See the [acceptance matrix](../phases/phase-08-report.md).

## Phase 7 implementation

Run `cargo test --locked -p meshdrive-coordinator recovery` and both recovery demo commands from the README. The TLS fault test interrupts a replacement between node publication and coordinator confirmation. See [recovery](../architecture/recovery-repair.md).

Run both secure demos, both --legacy demos, --rf1 and cargo audit. Render with `python3 deploy/render_mermaid.py google-chrome /path/to/mermaid.min.js` using Mermaid 11.12.0. See [secure operation](../security/secure-cluster.md).

Run cargo test --workspace --locked and both deploy/demo.py modes from the root README. The process checks verify physical placements, restart, duplicate upload, owner outage and recovery.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Test Pyramid & Invariant Traceability

| Invariant | Verification Method | Earliest Phase |
|---|---|---|
| **INV-001** Manifest Integrity | Unit + SQLite migration/commit tests | Phase 2, 3 |
| **INV-002** Replica Uniqueness | Placement unit tests + property-based tests | Phase 5 |
| **INV-003** Commit Safety | Upload failure injection before commit | Phase 3, 5 |
| **INV-004** Immutable Payloads | Conflicting `PUT` → `409 Conflict` test | Phase 2, 4 |
| **INV-005** Integrity Verification | Bit-flip tamper test on `.mchk` file | Phase 2, 6 |
| **INV-006** Safe Reclamation | Concurrent GC vs re-upload & active download tests | Phase 7, 11 |
| **INV-007** Bounded Resources | Large-file streaming memory/concurrency cap tests | Phase 2, 11 |
| **INV-008** Secret Isolation | Node request inspection + log redaction tests | Phase 6, 11 |
| **INV-009** Interface Parity | CLI & Playwright E2E tests against live coordinator | Phase 8, 9 |
| **INV-010** Capacity Safety | Concurrent placement & `507` quota tests | Phase 5, 11 |
| **INV-011** No Silent Downgrade | Upload with `< RF` healthy nodes fails | Phase 5 |
| **INV-012** Singleton Coordinator | Double-start `flock` rejection test | Phase 3, 10 |

- **Property-Based Tests:** Chunking + reconstruction round-trip; manifest order preservation; placement never selects duplicate `NodeId`; modified ciphertext always fails AEAD decryption.
- **Deterministic Synchronization:** Tests must use barriers, channels, or explicit state polling—never arbitrary `sleep()` calls as primary synchronization.

---

## 2. Benchmarking Methodology (Phase 12)

- **Workloads:** Empty files, many small files (1–64 KiB), large files (100 MiB–1 GiB), random vs highly duplicated datasets, concurrent uploads/downloads, and repair under foreground load.
- **Metrics:** Throughput (MiB/s), P50/P99 latency, peak RSS memory, CPU %, dedup ratio, replication overhead, failure detection time, and repair duration.
- **Baseline-First Rule:** Measure baseline → profile bottleneck → change one variable → re-measure. Always record OS, CPU, disk, Rust toolchain, build profile (`--release`), chunk size, `RF`, and explicitly label single-disk Docker results.
