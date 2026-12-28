# Phase 8.3 defensive engineering assessment

**Reviewed baseline** [c69bd81697fa4960a73b072d3165afb9258becdb](https://github.com/muneeb-anjum0/meshDrive/commit/c69bd81697fa4960a73b072d3165afb9258becdb) on `main`

**Scope limitation** This was a limited, control-focused defensive engineering assessment, not a comprehensive vulnerability audit. It provides no security certification or assurance that unreviewed components are secure or that MeshDrive is vulnerability-free.

## 1. Executive summary

MeshDrive has a substantial defensive foundation for a pre-release storage engine. The reviewed paths implement authenticated encryption, protected service communication, immutable publication, transactional metadata updates, bounded concurrency, integrity checks and automated recovery.

The principal change in Phase 9 will be the browser trust boundary. The backend supports planning the interface. Before implementing privileged browser workflows, agree on authentication, session management, authorization and safe presentation of data. Production readiness remains unestablished.

| Area | Assessment |
| --- | --- |
| Architecture and trust | Boundaries established |
| Encryption and data protection | Strong implementation evidence |
| Service authentication and input validation | Established controls |
| Authorization | Intentionally limited to a single administrator |
| Filesystem safety | Substantial controls in reviewed paths |
| Credential management | Established with operational limitations |
| Database consistency and recovery | Substantial implementation and regression evidence |
| Dependencies | One known maintenance advisory |
| CI | Successful baseline with further pinning recommended |
| Deployment isolation | Suitable for development demonstrations |
| Browser security | Design decisions outstanding |

## 2. Review scope and methodology

The review confirmed a clean working tree, matching local and remote branches and a successful [hosted Phase 8.2 run](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52270679418) on the exact baseline. That run confirmed the checkout upgrade in the hosted environment and resolved the pending CI status in the [Phase 8.2 report](phase-08.2-report.md).

The review combined Phase 8.2 inspection with read-only checks of the [README](../../README.md), [security policy](../../SECURITY.md), workspace and crate manifests, lockfile, architecture, decision records, security and deployment guidance, engineering reports through 8.2, selected implementation and regression paths across seven crates, Docker configuration, CI workflow and hosted logs.

The reviewer compared documented responsibilities with source and existing test evidence. Builds, dependency scans and deployment demonstrations were not rerun during the assessment. The scope excluded exhaustive line-by-line review, penetration testing, exploit development, independent cryptographic analysis and inspection of production infrastructure.

A **verified control** has supporting implementation or execution evidence. A **documented limitation** is an acknowledged boundary. A **maintenance concern** concerns tooling, dependencies or operations. **Verification incomplete** means the available evidence does not establish the full claim. A **future requirement** belongs to planned work.

Priorities indicate scheduling, not vulnerability severity. P0 denotes a release blocker, P1 the next relevant phase, P2 operational hardening or system verification and P3 longer-term work. Confidence applies only to the observations described.

## 3. Architecture and trust boundaries

```text
Administrator -> CLI / Rust SDK
                      |
             TLS + admin bearer
                      |
                Coordinator ---- SQLite and data key
                      |
             TLS + node credentials
                      |
             Node 1   Node 2   Node 3
             Encrypted immutable generations
```

The coordinator owns authentication, metadata, manifests, encryption, placement, capacity accounting, recovery and node lifecycle decisions. Nodes serve authenticated internal operations and retain opaque generations.

| Boundary | Assumption and consequence |
| --- | --- |
| Coordinator and host | Trusted with plaintext, process access, configuration, keys and credentials |
| SQLite | Authoritative for ownership, manifests and recovery |
| Nodes | Independently fallible. Verify payloads and retain independent copies. A receipt cannot prove future retention. |
| Network and private CA | Treat traffic as untrusted. Trust the private CA for service identity. |
| Administrator and CLI host | Privileged access to credentials and downloaded plaintext |
| Future browser | Requires explicit session, request and content controls |

The architecture fits the stated scope. Coordinator compromise is outside the storage-node confidentiality guarantee. Distributed consensus remains out of scope.

See the [overview](../architecture/overview.md), [threat model](../security/threat-model.md), [coordinator decision](../adr/0002-centralized-coordinator-and-sqlite.md), [authenticated storage](../adr/0016-authenticated-storage.md), [automatic recovery](../adr/0017-automatic-recovery.md) and [client architecture](../adr/0018-client.md).

## 4. Defensive controls by crate

Confidence is high for the specific implementation paths below. Wider operational guarantees require separate verification.

### meshdrive-core

[Typed identities](../../crates/meshdrive-core/src/identity.rs), [digests](../../crates/meshdrive-core/src/digest.rs), [hashing](../../crates/meshdrive-core/src/hashing.rs), [manifests](../../crates/meshdrive-core/src/manifest.rs) and [capacity types](../../crates/meshdrive-core/src/capacity.rs) centralize invariants alongside shared configuration, replication and logging primitives. Logical chunk identity is separate from physical generation identity. Tests reject malformed and unexpected UUID representations. Workspace lints forbid unsafe code in participating crates.

Retain shared validation, typed identifiers and property tests for domain and serialization boundaries.

### meshdrive-protocol

[API](../../crates/meshdrive-protocol/src/api.rs), [node](../../crates/meshdrive-protocol/src/node.rs), [recovery](../../crates/meshdrive-protocol/src/recovery.rs) and [version](../../crates/meshdrive-protocol/src/version.rs) types separate public and internal contracts. [TLS configuration](../../crates/meshdrive-protocol/src/tls.rs#L82) selects TLS 1.3 for servers and the module handles private files defensively.

Keep internal contracts separate, document browser authentication independently and retain compatibility tests when adding response fields.

### meshdrive-storage

[Layout](../../crates/meshdrive-storage/src/layout.rs#L121) derives paths from generation IDs. [Storage publication](../../crates/meshdrive-storage/src/store.rs#L206) and the [development store](../../crates/meshdrive-storage/src/development.rs) use staged files and atomic filesystem operations. Directory synchronization, matching-payload idempotency, conflict rejection and payload checks support immutable publication.

[Concurrent writes](../../crates/meshdrive-storage/tests/concurrent_writes.rs) cover identical, conflicting and independent generations. [Integrity tests](../../crates/meshdrive-storage/tests/roundtrip_and_integrity.rs) cover missing and corrupted payloads and output protection. Preserve immutability for crash recovery, deduplication and repair. Defer physical collection until lifecycle guarantees are established.

### meshdrive-coordinator

The coordinator holds the administrator boundary, encryption authority and authoritative state.

- [Authentication](../../crates/meshdrive-coordinator/src/auth.rs#L106) uses constant-time digest comparison. [Routing](../../crates/meshdrive-coordinator/src/api.rs#L41) applies authentication and readiness checks to protected operations and separates public health and readiness endpoints. One administrator controls the cluster.
- [Filename validation](../../crates/meshdrive-coordinator/src/services.rs#L54) checks empty names, UTF-8 byte length, reserved directory references, separators and control characters for upload and rename.
- [Cryptographic context](../../crates/meshdrive-coordinator/src/crypto.rs#L63), [sealing](../../crates/meshdrive-coordinator/src/crypto.rs#L94) and [opening](../../crates/meshdrive-coordinator/src/crypto.rs#L122) implement versioned XChaCha20-Poly1305 envelopes with fresh nonces and authenticated associated data. The data path verifies physical and plaintext integrity. Key provisioning, loading and sensitive memory handling are present. [Envelope tests](../../crates/meshdrive-coordinator/src/crypto.rs#L208) provide regression evidence.
- [Metadata](../../crates/meshdrive-coordinator/src/metadata.rs#L112), [placement](../../crates/meshdrive-coordinator/src/replication.rs), [repair ownership](../../crates/meshdrive-coordinator/src/replication/recovery.rs#L165), [configuration](../../crates/meshdrive-coordinator/src/config.rs#L264) and [process locking](../../crates/meshdrive-coordinator/src/lock.rs) support durability, admission and recovery. Preserve the separation between database transactions and remote operations during frontend development.

### meshdrive-node

[Node-specific authentication](../../crates/meshdrive-node/src/auth.rs#L62) uses constant-time comparison. [Internal routing](../../crates/meshdrive-node/src/api.rs#L75) and [middleware](../../crates/meshdrive-node/src/api.rs#L105) separate authenticated operations from public health. The service bounds concurrent reads and writes and uses immutable publication, [capacity accounting](../../crates/meshdrive-node/src/capacity.rs), [persistent identity](../../crates/meshdrive-node/src/identity.rs) and [explicit network configuration](../../crates/meshdrive-node/src/config.rs#L167).

[Node tests](../../crates/meshdrive-node/tests/node_integration.rs) cover authentication isolation, HTTP storage operations, verification, concurrent quota admission, restart reconstruction and invalid identity handling. Keep plaintext and data keys outside nodes.

### meshdrive-client

[Connection settings](../../crates/meshdrive-client/src/lib.rs#L155) and [operations](../../crates/meshdrive-client/src/operations.rs) centralize transport and proxy behavior. [Staging](../../crates/meshdrive-client/src/streaming.rs#L49), [streaming download](../../crates/meshdrive-client/src/streaming.rs#L186) and [publication](../../crates/meshdrive-client/src/streaming.rs#L261) combine directory handles, content verification, temporary files, no-clobber behavior and synchronization. Preserve the distinction between HTTP completion and verified local publication in future clients.

### meshdrive-cli

[Configuration](../../crates/meshdrive-cli/src/config.rs) separates profiles and handles private credentials and input. [Atomic writes](../../crates/meshdrive-cli/src/config.rs#L91), [credential association](../../crates/meshdrive-cli/src/config.rs#L260) and [loading](../../crates/meshdrive-cli/src/config.rs#L274) bind stored credentials to endpoint and CA information. The CLI uses the SDK and supports [structured output](../../crates/meshdrive-cli/src/output.rs). [Logout](../../crates/meshdrive-cli/src/config.rs#L293) removes the local credential. Other holders retain access until server-side replacement.

## 5. Configuration and deployment

The [secure cluster guide](../security/secure-cluster.md) and [deployment model](../deployment/deployment-model.md) cover private CA provisioning, certificates, distinct admin and node credentials, service directories, data keys and credential replacement. Keep historical plaintext modes isolated from persistent deployments. Both daemons restrict network binding through explicit configuration.

[Compose](../../deploy/compose.yaml) sets a read-only root filesystem, drops all capabilities, enables no-new-privileges, uses the configured owner UID and GID, isolates storage traffic on an internal network, publishes the coordinator on loopback and separates service mounts with SELinux relabeling. The [Dockerfile](../../deploy/Dockerfile) uses a minimal scratch runtime.

The lab shares a host, OS, physical failure domain and Docker administration authority. It demonstrates separate services. Multi-host resilience needs independent verification with documented operator responsibilities.

The lab CA and service certificates are short-lived. Operators handle renewal and restart. Track expiry, notification thresholds and replacement procedures to protect availability. Verify valid replacement, expiry handling, trust consistency and recovery after renewal.

## 6. Dependencies and CI

The [lockfile](../../Cargo.lock) contains 290 packages. Rust 1.100.1 is pinned separately.

| Package | Baseline version |
| --- | --- |
| Tokio | 1.54.1 |
| Axum | 0.8.9 |
| SQLx | 0.9.1 |
| Reqwest | 0.12.28 |
| Serde | 1.0.230 |
| BLAKE3 | 1.8.9 |
| chacha20poly1305 | 0.11.0 |
| Chrono | 0.4.45 |

The Phase 8.2 local scan loaded 1,695 advisories, scanned 290 packages and reported zero known vulnerabilities and one maintenance warning. The hosted dependency step passed with the same Chrono warning. These are historical results.

[RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) identifies Chrono as unmaintained. Coordinator and node use it directly. Phase 8.2 found no compatible upgrade resolving the advisory. Retain visibility of the warning pending a dedicated migration with fixtures for persisted strings, API serialization, ordering and recovery scheduling.

The [workflow](../../.github/workflows/ci.yml) uses read-only contents permission, main push and pull request filters, pinned Rust, locked builds and tests, strict Clippy, auditing, both build profiles, native and Docker demos, diagram rendering and CLI integration.

| Action | Baseline reference |
| --- | --- |
| actions/checkout | Full SHA for v7.0.1 |
| dtolnay/rust-toolchain | Mutable master branch |
| Swatinem/rust-cache | Mutable v2 tag |

Following [GitHub secure-use guidance](https://docs.github.com/en/actions/reference/security/secure-use), verify upstream releases and pin the remaining actions by full SHA. Preserve inputs and toolchain, document updates and rerun hosted CI. Mutable references are a maintenance concern. The assessment found no evidence establishing compromise.

## 7. Database consistency and recovery

SQLite uses WAL, FULL synchronization, foreign keys and transactional publication. Durable ownership claims, reservations, persistent repair jobs, replica observations, startup reconciliation and single-process ownership support recovery.

[Phase 8.1](phase-08.1-report.md) distinguished retirement during replica selection from missing or invalid routes and required affected-row validation on the repair ownership update. See the [retirement regression](../../crates/meshdrive-coordinator/src/replication.rs#L657) and [repair transaction](../../crates/meshdrive-coordinator/src/replication/recovery.rs). The original intermittent SQLx diagnostic remains unexplained.

The [demo harness](../../deploy/demo.py#L605) requires `PRAGMA integrity_check` to return ok and `PRAGMA foreign_key_check` to return no violations. All nine hosted demonstrations reported success. Structural checks alone cannot establish every application invariant.

The [cold backup procedure](../security/secure-cluster.md#L140) preserves metadata, storage, identities and configuration together, with separate custody of the original data key. Establish a repeatable isolated restore of a populated system. Check manifests against generations, decrypt with the original key, compare files with independent digests, confirm jobs resume consistently and record operator steps and recovery time. If online backup is introduced, use a [SQLite-supported consistent snapshot](https://www.sqlite.org/backup.html) and coordinate the remaining state separately.

## 8. Regression coverage

| Baseline evidence | Result |
| --- | --- |
| Rust workspace | 120 passed |
| Python CLI integration | 15 passed |
| Secure native and Docker demonstrations | 3 native and 3 Docker passed |
| Historical compatibility | 2 native and 1 Docker passed |
| SQLite consistency | 9 integrity and 9 foreign-key checks passed |
| Mermaid | 59 of 59 rendered |
| Formatting, strict Clippy, locked check, debug and release builds | Passed |
| Hosted CI | Passed |

In addition to the crate tests above, [API tests](../../crates/meshdrive-coordinator/tests/api_and_files.rs) cover administrator boundaries. [Concurrency and recovery](../../crates/meshdrive-coordinator/tests/concurrency_and_recovery.rs) cover deduplication, stale ownership and restart. [Distributed tests](../../crates/meshdrive-coordinator/tests/distributed_cluster.rs) cover replica recovery. [Coordinator hardening](../../crates/meshdrive-coordinator/tests/hardening_phase_3_1.rs) covers process ownership and corruption. [Python integration](../../deploy/test_cli.py) exercises TLS, credentials and publication races. Deployment demos cover replacement and drain. Envelope vectors and property tests exercise format handling. Counts alone do not establish comprehensive coverage.

## 9. Limitations and assurance register

These are scope and lifecycle observations. No exploitability rating is assigned.

| ID | Concern | Classification | Priority | Confidence |
| --- | --- | --- | --- | --- |
| R01 | Browser authentication and sessions | Future requirement | P1 | High |
| R02 | Single administrator | Documented limitation | P1 | High |
| R03 | Credential lifecycle and revocation | Operational limitation | P1 | High |
| R04 | Encryption key lifecycle | Documented limitation | P2 | High |
| R05 | Automated backup and restoration | Verification incomplete | P2 | High |
| R06 | Certificate lifecycle | Operational limitation | P2 | High |
| R07 | Chrono | Maintenance concern | P2 | High |
| R08 | Mutable CI references | Maintenance concern | P2 | High |
| R09 | Independent physical failure domains | Verification incomplete | P2 | High |
| R10 | Extended reliability | Verification incomplete | P2 | Medium |
| R11 | Coordinator availability | Architectural limitation | P3 | High |
| R12 | Physical garbage collection | Deferred functionality | P3 | High |

Coordinator downtime can halt access despite intact replicas. Document health reporting, recovery procedures and availability objectives. SQLite exposes names, lengths, plaintext digests, deduplication relationships, placement and operational history. Restrict metadata access and protect backups.

Permanent key loss can make replicas unusable. Test offline custody and plan replacement separately. Static service and admin credentials need inventory, assigned ownership, replacement and revocation procedures. Logical deletion does not erase stored generations. Communicate this distinction in every client.

Sustained workloads, long-running recovery, resource pressure, independent hosts, operational restores and wider platform compatibility require further evidence in Phases 10 through 12.

## 10. Browser requirements for Phase 9

The [web design](../interfaces/web-ui-design.md) and original [threat model](../security/threat-model.md) contain preliminary Phase 0 proposals. Browser controls remain future requirements.

1. Define authentication, session creation, expiry, renewal, failure handling, logout and server-side invalidation. Separate browser sessions from service credentials. Avoid persistent admin bearers in browser-accessible storage. For cookies, specify HttpOnly, Secure, SameSite and expiry following [OWASP session guidance](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html).
2. Keep authorization at the coordinator. Display permitted operations, honor server responses and handle expired authentication consistently. Retain single-admin scope explicitly. Confirm destructive actions.
3. Define and test protection for state-changing cookie-authenticated requests. Combine appropriate cookie policy with an established CSRF protection pattern following [OWASP guidance](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html).
4. Use framework text rendering for filenames, node names, search results, errors, transfer details and repair messages. Specify downloaded-content handling.
5. Distinguish upload initiation, acknowledgement, commit, download initiation, completion, verification and uncertain outcomes. Use the SDK as a behavioral reference and document browser limits on local publication.
6. Explain logical deletion, draining, retirement, reduced replication, blocked repair, capacity shortages and loss of the last readable copy. Confirmations should reflect the current coordinator state and operation.

## 11. Prioritized recommendations

| ID | Recommended work and acceptance evidence |
| --- | --- |
| P1-01 | Approve a browser authentication architecture decision record. |
| P1-02 | Document login, expiration, renewal and logout behavior. |
| P1-03 | Test approved browser request protections. |
| P1-04 | Verify coordinator authority through API and UI contract tests. |
| P1-05 | Test metadata rendering in components. |
| P1-06 | Verify upload and download semantics in integration tests. |
| P1-07 | Publish operator and administrator credential lifecycle guidance. |
| P2-01 | Rehearse repeatable backup and restoration. |
| P2-02 | Verify key custody and recovery. |
| P2-03 | Monitor certificate expiry and rehearse renewal. |
| P2-04 | Establish administrator credential replacement procedures. |
| P2-05 | Plan Chrono migration with compatibility fixtures. |
| P2-06 | Pin remaining third-party CI actions to verified commits. |
| P2-07 | Establish structured operational event reporting. |
| P2-08 | Document deployment configuration baselines. |
| P2-09 | Define availability and recovery objectives. |
| P2-10 | Verify independently provisioned multi-host deployments. |
| P2-11 | Expand restoration and restart verification. |
| P2-12 | Exercise sustained concurrent workloads. |
| P2-13 | Extend browser authentication and authorization regression coverage. |
| P2-14 | Verify operating procedures across supported platforms. |

Longer-term P3 work includes roles if product scope expands, automated key lifecycle management, independent design of safe physical collection and reassessment of coordinator availability after collecting operational evidence. See the [roadmap](../roadmap.md#3-phase-83-follow-up) for scheduling.

## 12. Phase 9 readiness

| Requirement | Assessment |
| --- | --- |
| Backend architecture, coordinator API and shared protocol | Established |
| Streaming, encryption, protected transport and service authentication | Implemented |
| Persistent metadata, recovery and node administration | Implemented |
| CLI and SDK behavioral references | Available |
| Database corrections and hosted Phase 8.2 CI | Verified |
| Dependency maintenance | Reviewed with known Chrono warning |
| Browser authentication, session lifecycle and request protection | Decisions required |
| Browser regression suite | Phase 9 work |
| Production operational readiness | Deferred |
| Independent security certification | Not established |

Proceed with Phase 9 planning. Approve browser security decisions before privileged implementation. The reviewed evidence provides no reason to reopen storage format, encryption, placement, schema or recovery architecture as a frontend prerequisite. Production deployment remains subject to operational hardening and full-system verification.

## 13. Review disposition

The read-only assessment ended with a clean tree at the baseline. It covered all seven crates within the stated limits, deployment configuration, dependency maintenance, CI configuration and hosted results. No remediation, frontend development, commits or pushes took place during the assessment. This report preserves the assessment for manual review. Recording it and its roadmap references is a separate documentation-only change.
