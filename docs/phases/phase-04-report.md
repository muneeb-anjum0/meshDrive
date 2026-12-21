# Phase 4 engineering report

21 December 2026 · Linux x86-64 · Rust and Cargo 1.100.1

## Executive summary

**Phase 4 complete for development use**. MeshDrive can store a file across three independent authenticated storage nodes through one coordinator. The coordinator retains the only authoritative manifest. Each generation has one physical owner. Losing any required owner interrupts retrieval until the owner returns.

## Independent final audit

The prior 71-test result missed failure paths at the boundaries between SQLite, HTTP and the filesystem. The revised suite runs 78 test functions. Seven are new and several existing tests now check stronger properties. All 58 items in the original section 46 checklist are evaluated below for development use.

| Finding | Correction | Regression evidence |
|---|---|---|
| A filesystem sample could precede settlement of a concurrent reservation, counting neither the reservation nor its disk use. Unwinding could also release an ambiguous reservation. | Sample free space under the reservation mutex. On panic retain the byte charge until restart. | Node quota contention, restart, outstanding reservations and unwind tests |
| Generation ownership was unique only per generation and node pair. File commit depended on application control flow for receipt validity. | Migration 0003 adds a unique generation index and a manifest insertion trigger checking active generation, verified placement, digest and length in the file transaction. | unavailable_owner_and_invalid_receipt_cannot_commit deliberately changes a receipt to UNCERTAIN inside a rollback-only test transaction. The trigger refuses the insert. |
| An endpoint could change identity between a poll and PUT. | Bind payload requests and responses to the registered UUID. Validate the stored credential path again for polling and I/O. | The same test restarts a different UUID at the original address with the same credential. The attempted write remains uncertain and no new file commits. |
| A lost body after successful response headers escaped reconciliation. Opposite created flags and HTTP statuses were accepted. | Verify the exact generation when the receipt body is unreadable. Reject contradictory evidence. | incomplete_receipt_is_reconciled_but_contradictory_receipt_fails and the timed-out PUT test |
| Duplicate enrollment could send a token to a different endpoint before the SQL conflict. Saved admin credentials were insufficiently checked. | Serialize enrollment, preflight ID and endpoint conflicts, check private file type, mode, link count and inode, bound reads, redact admin verifier debug output and reject noncanonical URLs. | Duplicate registration against an unreachable endpoint, public and aliased secret checks, endpoint validation |
| The poller could report a changed quota incorrectly, accept old telemetry or debit a destination after its eligibility changed. | Poll immediately, skip missed ticks, validate timestamp and capacity, refresh configured quota transactionally, and recheck freshness, protocol and intent during debit. | health_threshold_recovery_staleness_and_credential_scope includes a quota change across restart. |
| A cancelled upload could leave a committed RECEIVING row before its cleanup guard was armed. The singleton lock could be released before SQLite finished closing. | Preallocate the upload ID and arm cancellation cleanup before awaiting creation. Retain ownership through pool close. Both daemons observe unexpected driver termination. | Cancellation and shutdown tests, including a held SQLite connection and a cancelled node driver with a retained router. The narrow commit scheduling window was reviewed in code. |
| A Content-Length client could finish without polling for the final file digest. | Verify before emitting the last frame and check empty-file digests before returning the response. | corrupt_file_digest_cannot_yield_the_last_content_length_frame covers zero, one and multiple chunks. |
| The upgrade fixture contained only settings. The demos checked three objects without requiring three distinct owners. | Seed an actual Phase 3 manifest and immutable payload, reconstruct after migration and reject mode switching. Require all three distinct owners and reject an offline duplicate in both demos. | Targeted migration test and process transcripts summarized below |
| The roadmap and design diagrams blurred future and implemented features. A historical Mermaid sequence failed parsing. | Separate current data paths from future designs, correct the roadmap and repair the recovery sequence. | All 31 Mermaid blocks in README and docs rendered with Mermaid 11.12.0 in headless Chromium. |

The original local store, envelope, manifest semantics, idempotency behavior, WAL durability settings, startup recovery and historical regression tests remain in place. The new migrations are additive. No dependency was added during this audit. The repository CI runs the locked Rust checks and both deployments. Hosted CI was inspected but not executed.

## Takeover audit and implementation matrix

The checkout was on main with twelve changed tracked files, an empty index diff and untracked node, protocol, migration, client and test files. Attribution below uses the handover and working tree against HEAD. Git cannot identify the author of uncommitted lines. No temporary branches or conflicting history appeared. The baseline locked workspace check passed. The baseline test build failed because the coordinator integration test lacked a node dev dependency. Adding that dependency exposed a failing restart quota test. Initial Clippy also rejected a test allocation.

Paths below are relative to crates. C denotes meshdrive-coordinator, N denotes meshdrive-node, P denotes meshdrive-protocol and S denotes meshdrive-storage. D and N-tests refer to the distributed_cluster and node_integration suites.

| Initial subsystem | Correction and final behavior | Files | Evidence |
|---|---|---|---|
| Partial lifecycle controller | Atomic admission, checked download entry, internal cleanup guard, server task owns runtime even on cancellation, blocking work keeps ownership, signal handling and joined polling | C/src/{lock,startup,services,main}.rs, N/src/{startup,api}.rs | D admission, cancellation and drop tests, hardening_phase_3_1 |
| Existing daemon and dual locks | Sync identity parents, reject a missing pair over existing storage, reject malformed or inconsistent IDs | N/src/{identity,config,startup}.rs | N-tests identity and restart |
| Existing bearer middleware with wrong verifier algorithm | SHA-256 and constant-time verification. Private create-new provisioning and per-ID secret paths. Secret-safe config errors | N/src/auth.rs, C/src/{cluster,services}.rs | N-tests auth, D credential scope, both demos |
| Existing immutable handlers and quota with broken restart accounting | Count payloads and staging, reserve filesystem headroom, retain accounting inside blocking publication, support full-quota duplicate verification | N/src/{capacity,api}.rs, S/src/{store,layout}.rs | N-tests quota, duplicate, interrupted and invalid writes, storage concurrency tests |
| Shared DTOs and partial HTTP client | Bound chunked responses and JSON, reject incorrect digest headers, contradictory verification, invalid capacity and incompatible nodes. No redirect-enabled fallback | P/src/node.rs, C/src/cluster.rs | D remote faults and protocol checks |
| Existing registry and serial polling | Check identity, health and capacity with eight concurrent observations at most. Exclude stale observations from eligibility | C/src/{metadata,services,api,startup}.rs | D threshold, restart, stale and recovery tests |
| Defective placement transactions | Removed unrelated global WRITING updates. Debit the estimate with the intent, check live claim at confirmation, preserve unresolved objects | C/migrations/0002_storage_nodes.sql, C/migrations/0003_single_copy_invariants.sql, C/src/metadata.rs | D concurrent uploads and recovery, physical placement inspection |
| Duplicated mode-specific I/O | RemoteAdapter implements PayloadTransport. Local and remote data follow one encoding, deduplication and reconstruction pipeline. Reject unsupported RF | C/src/{startup,cluster,services,api}.rs | D empty, single, concurrent identical, multi-chunk, corrupt-object and RF cases |
| Additive migration lacked upgrade evidence | Run the original SQLx migration, seed a local file, apply current migrations, verify reconstructed data and identity and reject mode switch | C/tests/distributed_cluster.rs | phase_three_upgrade_keeps_local_identity_and_rejects_mode_switch |
| Missing process demo, deployment, CI coverage and handover | Native and container smoke harness, persistent Compose option, release and demo CI steps, README, design notes and ADR 0014 | deploy/, .github/workflows/ci.yml, docs/ | Commands below, local execution only |

## Architecture and consistency

```mermaid
flowchart LR
    Client --> Coordinator
    Coordinator --> Claims[(SQLite claims and manifests)]
    Coordinator --> Codec[Chunking and MDDEV01]
    Codec --> Transport[PayloadTransport]
    Transport --> Local[Local mode]
    Transport --> Remote[RemoteAdapter]
    Remote -->|Authenticated HTTP| Node
    Node --> Quota --> Store[Immutable store]
    Local --> Store
```

See [ADR 0014](../adr/0014-remote-storage.md) for the transaction boundaries, identity recovery and deployment trust assumptions. A new digest enters CREATING. Its intended owner is persisted before network I/O. Confirmation precedes conditional activation and manifest commit. An existing digest requires successful physical verification. Reads use only confirmed metadata, independently check encoded and decoded bytes and verify the final stream. Local storage is never opened as a remote fallback.

## Security and reliability review

The audit followed actual request, cancellation and recovery paths. Failure handling now keeps cleanup armed until the terminal transaction succeeds. A cancelled node handler cannot release an in-flight blocking write's reservation or operation guard. Concurrent publication can expose a hard link before directory sync. Both verification as write evidence and duplicate acceptance now synchronize the file and shard. Shard creation also synchronizes its parent when another writer created it.

Transport limits apply even without Content-Length. A valid verification answer must match generation, length and digest. A failed verification or 404 cannot prove an earlier PUT will never publish. Retries use the same generation. Failed upload cleanup scopes uncertainty to its claims. Startup handles outstanding writes globally only during recovery. The release policy favors unreachable orphans over unsafe deletion.

The endpoint policy allows HTTP loopback by default and single-label service names with explicit Docker opt-in. Enrollment is a trusted administrative action. Protect DNS and the entire host directory, including config, verifier, credential files and SQLite. There is no TLS, hostile-node tolerance or payload confidentiality. No physical DELETE route is installed. Secret values are excluded from node summaries and request URLs.

## Dependencies

The only new package name in the lockfile relative to HEAD is the workspace member meshdrive-node 0.1.0. Existing locked packages now used directly include reqwest 0.12.28 for pooled HTTP, rustix 1.1.6 for statvfs, sha2 0.10.9 for credential verification and subtle 2.6.1 for constant-time equality. The coordinator uses the node crate only in tests. No external service or toolchain upgrade was needed.

## Verification

| Command | Result | Tests or observation |
|---|---|---|
| `cargo fmt --all -- --check` | PASS | Formatting clean |
| `cargo check --workspace --locked` | PASS | Workspace compiled |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS | Zero warnings |
| `cargo test --workspace --locked` | PASS | 78 passed, 0 failed, 0 ignored |
| `cargo build --workspace --locked` | PASS | Debug build |
| `cargo build --workspace --release --locked` | PASS | Optimized build |
| `cargo run -p meshdrive-storage --example local_demo --locked` | PASS | Reconstruction verified |
| `cargo run -p meshdrive-coordinator --example coordinator_demo --locked` | PASS | Restart and logical deletion verified |
| `cargo test -p meshdrive-node --test node_integration --locked` | PASS | 9 passed |
| `cargo test -p meshdrive-coordinator --test distributed_cluster --locked` | PASS | 12 passed |
| `cargo test -p meshdrive-coordinator --test distributed_cluster phase_three_upgrade --locked` | PASS | 1 passed |
| `git diff --check` | PASS | No whitespace errors |
| `python3 deploy/demo.py` | PASS | Four processes |
| `python3 deploy/demo.py --docker` | PASS | Compose config, build and smoke test |

Totals count test functions, including property tests once each. Targeted reruns are subsets. The original 56 tests remain in the workspace. GitHub-hosted Actions was not dispatched.

## Distributed demonstration

| Run | Processes | Confirmed owners | Verified SHA-256 | Outage and recovery |
|---|---|---|---|---|
| native | 1 coordinator, 3 nodes | 3 of 3 | `8b5057cfa63257d98d23e5829fdffa0389f41146c6db6cf21e43828fc393e268` | IncompleteRead, then exact match |
| docker | 1 coordinator, 3 nodes | 3 of 3 | `10bf4813066b93043bfcd30413be1047874b0fcd2620e9846d1abd7f69711d30` | IncompleteRead, then exact match |

Each run used a new random 9 MiB file. The harness compared bytes directly, printed SHA-256, inspected SQLite placements and checked corresponding physical files. After stopping and restarting all four services it downloaded again, uploaded a duplicate and counted three stored objects. It stopped an actual owner, waited for two eligible nodes, observed HTTP 503 on duplicate upload and IncompleteRead on download, restarted that owner and verified exact reconstruction. A partial HTTP stream is a failed transfer even when the initial status was 200.

The first scratch image failed to load libgcc because the host library directories were inaccessible to the container user. The corrected image supplies the dynamic library search path and traversable runtime directories. Compose uses separate bind mounts, an internal storage network, a loopback coordinator port and no published node ports. The smoke test deletes only its own temporary project. See [deployment instructions](../deployment/deployment-model.md).

## Acceptance


### Architectural acceptance

RemoteAdapter, shared P contracts, C services, both process demos

| Criterion | Result |
|---|---|
| Independent storage node daemon exists. | PASS |
| Actual HTTP communication connects coordinator and nodes. | PASS |
| Shared protocol contracts are maintained. | PASS |
| Storage transport and payload encoding remain separated. | PASS |
| Existing architecture remains coherent. | PASS |
| Coordinator remains authoritative. | PASS |
| No accidental implementation of later-phase functionality. | PASS |

### Storage acceptance

N-tests, S concurrent_writes and chunk_store, restart demos

| Criterion | Result |
|---|---|
| Immutable payload writes are durable. | PASS |
| Existing generations cannot be overwritten. | PASS |
| Matching writes are idempotent. | PASS |
| Conflicting writes are rejected. | PASS |
| Payload integrity is independently verified. | PASS |
| Node quotas are actually enforced. | PASS |
| Concurrent writes cannot bypass quota enforcement. | PASS |
| Node storage survives restart. | PASS |

### Distributed acceptance

D, migration test and both physical placement checks

| Criterion | Result |
|---|---|
| Multiple independent nodes can run simultaneously. | PASS |
| Coordinator registers and identifies them. | PASS |
| Real health observations are persisted. | PASS |
| Eligible node selection functions correctly. | PASS |
| Remote uploads work. | PASS |
| Remote downloads reconstruct exact bytes. | PASS |
| Placement information survives restart. | PASS |
| Persistent deduplication remains valid. | PASS |
| Existing local-mode functionality is preserved where supported. | PASS |
| No silent local fallback exists. | PASS |
| Unsupported replication factors are rejected. | PASS |

### Reliability acceptance

D fault and lifecycle tests, hardening_phase_3_1, concurrency_and_recovery, outage demos

| Criterion | Result |
|---|---|
| Network timeouts are bounded. | PASS |
| Ambiguous remote writes are handled conservatively. | PASS |
| Failed uploads do not become successful committed files. | PASS |
| Cancellation does not corrupt authoritative state. | PASS |
| Existing singleton guarantees remain valid. | PASS |
| Health polling terminates safely. | PASS |
| Network failures produce meaningful errors. | PASS |
| Corruption is detected. | PASS |
| Restart persistence is tested. | PASS |

### Security acceptance

N-tests, D endpoint and fault cases, auth and router inspection, ADR 0014

| Criterion | Result |
|---|---|
| Internal node APIs enforce authentication. | PASS |
| Credentials are appropriately protected. | PASS |
| Constant-time verifier comparison is implemented. | PASS |
| Untrusted node endpoints are rejected according to policy. | PASS |
| Automatic redirects are disabled. | PASS |
| Input sizes are bounded. | PASS |
| Unsafe deletion is not enabled. | PASS |
| Development plaintext storage limitations are documented. | PASS |

### Engineering acceptance

Verification table, CI diff and second execution-path review

| Criterion | Result |
|---|---|
| All historical regression tests pass. | PASS |
| Required Phase 4 tests pass. | PASS |
| Formatting passes. | PASS |
| Workspace compilation passes. | PASS |
| Clippy passes with zero warnings. | PASS |
| Debug and release builds pass. | PASS |
| Existing demonstrations pass. | PASS |
| Real distributed demonstration passes. | PASS |
| CI configuration is maintained. | PASS |
| Documentation matches implementation. | PASS |
| No known unresolved critical or high-severity defects remain. | PASS |

### Deployment acceptance

deploy/compose.yaml, deploy/demo.py --docker and deployment guide

| Criterion | Result |
|---|---|
| Three-node Docker Compose configuration exists. | PASS |
| Separate persistent node storage is configured. | PASS |
| Cluster setup is documented. | PASS |
| Compose smoke testing is executed successfully when Docker is accessible. | PASS |

## Limits and readiness

This acceptance concerns the single-copy development system. Unencrypted MDDEV01 payloads, plain HTTP and a single coordinator preclude production use. The coordinator database and node identities require independent backups. Local databases cannot switch to remote mode in place. A failed write can consume space until future reconciliation. Capacity observations can become stale, so nodes retain the final admission decision. A laptop cluster shares one hardware failure domain. The packaging harness depends on host Linux binaries and libraries. A real power cut and hostile network were not simulated.

Phase 5 can begin from this single-copy baseline after review. No known Phase 4 blocker remains. No Phase 5 scheduling, repair or encryption was implemented.

The 0003 migration intentionally refuses ambiguous pre-existing multi-owner rows. The node identity header requires upgrading the development coordinator and nodes together. Health timestamps require synchronized clocks. The first enrollment endpoint is trusted and HTTP bearer credentials require an isolated network. The node quota protects logical payload bytes, while external writers can still exhaust shared physical storage.

## Git inventory

Main and remote HEAD were both `8c9dd8d1d5978a07816375ad4aed69ed713c2f1b` at inspection. No staging, commit, push, branch deletion or history rewrite was performed. The working tree includes inherited and new changes together.

```text
 M .github/workflows/ci.yml
 M Cargo.lock
 M Cargo.toml
 M README.md
 M crates/meshdrive-coordinator/Cargo.toml
 M crates/meshdrive-coordinator/src/api.rs
 M crates/meshdrive-coordinator/src/auth.rs
 M crates/meshdrive-coordinator/src/config.rs
 M crates/meshdrive-coordinator/src/lib.rs
 M crates/meshdrive-coordinator/src/lock.rs
 M crates/meshdrive-coordinator/src/main.rs
 M crates/meshdrive-coordinator/src/metadata.rs
 M crates/meshdrive-coordinator/src/services.rs
 M crates/meshdrive-coordinator/src/startup.rs
 M crates/meshdrive-coordinator/tests/hardening_phase_3_1.rs
 M crates/meshdrive-protocol/src/lib.rs
 M crates/meshdrive-storage/src/layout.rs
 M crates/meshdrive-storage/src/store.rs
 M docs/api/client-api.md
 M docs/api/node-protocol.md
 M docs/architecture/consistency-durability.md
 M docs/architecture/download-pipeline.md
 M docs/architecture/failure-model.md
 M docs/architecture/invariants.md
 M docs/architecture/metadata-model.md
 M docs/architecture/overview.md
 M docs/architecture/recovery-repair.md
 M docs/architecture/replication-placement.md
 M docs/architecture/upload-pipeline.md
 M docs/deployment/deployment-model.md
 M docs/development/environment.md
 M docs/index.md
 M docs/roadmap.md
 M docs/security/threat-model.md
 M docs/testing/test-strategy.md
?? crates/meshdrive-coordinator/migrations/0002_storage_nodes.sql
?? crates/meshdrive-coordinator/migrations/0003_single_copy_invariants.sql
?? crates/meshdrive-coordinator/src/cluster.rs
?? crates/meshdrive-coordinator/tests/distributed_cluster.rs
?? crates/meshdrive-node/Cargo.toml
?? crates/meshdrive-node/src/api.rs
?? crates/meshdrive-node/src/auth.rs
?? crates/meshdrive-node/src/capacity.rs
?? crates/meshdrive-node/src/config.rs
?? crates/meshdrive-node/src/error.rs
?? crates/meshdrive-node/src/identity.rs
?? crates/meshdrive-node/src/lib.rs
?? crates/meshdrive-node/src/main.rs
?? crates/meshdrive-node/src/startup.rs
?? crates/meshdrive-node/tests/node_integration.rs
?? crates/meshdrive-protocol/src/node.rs
?? deploy/Dockerfile
?? deploy/compose.yaml
?? deploy/demo.py
?? docs/adr/0014-remote-storage.md
?? docs/phases/phase-04-report.md
```
