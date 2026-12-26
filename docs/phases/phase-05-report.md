# Phase 5 engineering report

## A. Executive summary

Complete for the development scope. Remote uploads default to two copies. A file can still be read during loss of one of those owners. Missing the required evidence prevents publication. All 82 acceptance criteria passed local review. Hosted Actions has not run on the uncommitted changes.

## B. Initial audit and baseline

The clean starting branch was `main` at `259454afa6a09a06b9ab4ef67b39fb1e6a90eb03`, matching origin. The coordinator already owned the SQLite WAL, claims, ordered manifests, lifecycle guards and credentials. Nodes enforced immutable publication and local quota. Migration 0003 and the adapter assumed one destination. The next successful health poll could replace a debit without knowing which writes it covered.

The unmodified workspace passed 78 tests on retry. The first run intermittently failed `singleton_lock_rejects_second_instance_until_first_exits` on reacquisition. Formatting, locked check, Clippy, both builds, the two Rust examples, diff check and the native and Docker single-copy demonstrations passed. The original distributed tests now explicitly configure RF1. The unsupported header case uses 6 because 2 is supported. Conflicting query and header values still fail.

## C. Architecture changes

[ADR 0015](../adr/0015-replication.md) and the [placement design](../architecture/replication-placement.md) specify the policy. Persist a file requirement of 1 through 5 and derive the maximum among committed references. Prefer unused known domains, greater remaining capacity and then ascending node UUID. A new upload can extend an existing generation only with independently verified source evidence and matching encoded input. A lower request never removes copies. DRAINING owners remain readable.

```mermaid
flowchart LR
    Upload --> Resolve[Resolve canonical generation]
    Resolve --> Verify[Verify existing owners]
    Verify --> Reserve[Reserve any deficit]
    Reserve --> Nodes[Publish shared immutable bytes]
    Nodes --> Evidence[Validate distinct receipts]
    Evidence --> Gate{Enough evidence at commit?}
    Gate -->|Yes| File[Publish manifest]
    Gate -->|No| Abort[Retain physical outcomes without manifest]
    File --> Read[Try recorded owners and verify bytes]
```

A bounded read tries one complete response at a time, then validates plaintext and the whole-file digest. Authentication failure, identity mismatch, timeout, unreachable owner, missing object, invalid response and corruption have separate stored observations. Verification counts physical checks separately from logical readability.

## D. Database migration

`0004_replication.sql` keeps migrations 0001 through 0003 unchanged. The renamed RF1 field is a compatibility marker. The new constrained column defaults to 1 for historical data. The generation/node primary key survives removal of the single-owner index. New tables hold reservation attempts and upload-specific evidence. The durable view matches generation descriptors and ledger outcomes. The final transaction rechecks upload evidence, the insertion trigger enforces sufficient distinct confirmed copies of the active generation, and remote manifest entries cannot be updated in place.

Tests built the original Phase 3 schema and the first three migrations respectively, with real stored objects. Both downloads succeeded. The remote fixture rejected inconsistent length, preserved the old UUID, quarantined an interrupted write, extended the same generation to RF3 and reopened with the original RF1 metadata.

## E. Capacity accounting

The node computes reported headroom B from quota, managed bytes, in-flight usage, physical free space and safety reserve. Coordinator balance A is debited once by encoded size P if A ≥ P. One transaction chooses and charges all new destinations. A node epoch rejects overlapping poll results. Confirmation gives no credit. At idle with no uncertainty A becomes B, and confirmed attempts settle once. When busy or uncertain, A is capped at min(A, max(0, B − pending − uncertain)). A legacy unresolved write without a ledger forces zero headroom. A busy snapshot can defer release credit to the next idle poll.

```mermaid
sequenceDiagram
    Poller->>SQLite: Snapshot epoch E
    Upload->>SQLite: Reserve 40 of 100 and advance epoch
    Competitor->>SQLite: Request 70
    SQLite-->>Competitor: Reject since 60 remains
    Poller->>SQLite: Old report of 100 at E
    SQLite-->>Poller: Discard overlapping result
    Upload->>SQLite: Confirm without credit
    Poller->>SQLite: Fresh idle report of 60
    SQLite-->>Poller: Settle once and retain 60
```

A timed-out 40-byte write stays charged even when a later observation says 100. Startup aborts interrupted owners, releases undispatched attempts, marks dispatched attempts uncertain, keeps confirmations and retires incomplete creations. No network request spans a write transaction. SQLite and node filesystems commit independently. A crash can leave extra objects, never an entitlement to count an unconfirmed copy.

## F. Implementation matrix

| Subsystem | Prior behavior | Final behavior | Source and evidence |
|---|---|---|---|
| Request | RF1 only | Validated per-file RF and idempotency matching | config.rs, api.rs, services.rs, replay and bounds tests |
| Placement | One ranked owner | Domain and capacity ranking with atomic reservation | replication.rs, eligibility and contention tests |
| Metadata | Unique generation index | Multiple owners with fenced evidence | 0004, metadata.rs, upgrade and direct-trigger tests |
| Publication | One PUT | Bounded parallel PUT and replacement | cluster.rs, replication.rs, forwarding proxy test |
| Reuse | Single verification | Verify or extend under a generation lock | services.rs, mixed RF fixture |
| Read | Fail on owner error | Bounded alternatives and all-owner verification | storage.rs, replication.rs, fallback and corruption tests |
| Operations | Health totals | Independent receipt, recency, domain and reservation counts | protocol node.rs, both outage demos |
| Deployment | Single-copy smoke | RF2 smoke and optional RF1 | deploy/demo.py, ci.yml, section I |

Coordinator filenames refer to [coordinator source](../../crates/meshdrive-coordinator/src/). Test evidence comes from [replication tests](../../crates/meshdrive-coordinator/src/replication.rs), [distributed_cluster](../../crates/meshdrive-coordinator/tests/distributed_cluster.rs), the existing lifecycle, integrity and [node tests](../../crates/meshdrive-node/tests/node_integration.rs). The protocol types live in [meshdrive-protocol](../../crates/meshdrive-protocol/src/).

## G. Security and reliability

Keep the admin and node secrets separate. Validate each stored URL and credential path before transport, refuse redirects and proxies, pin node identity and bound the body. Node quota remains authoritative. Upload permits and scoped futures bound concurrent work. A dropped upload invokes tracked cleanup. Admission closes before draining active operations. A failed remote operation never opens the local adapter.

## H. Verification evidence

Final workspace result was **89 passed, 0 failed, 0 ignored**. The 11 additions comprise five placement and reservation tests and six distributed tests. Targeted reruns passed 5 replication, 18 distributed, 9 node integration and 9 lifecycle tests. These repeat workspace tests. Clippy reported zero warnings. Both builds and all examples passed.

```text
PASS cargo fmt --all -- --check
PASS cargo check --workspace --locked
PASS cargo clippy --workspace --all-targets --locked -- -D warnings
PASS cargo test --workspace --locked
PASS cargo build --workspace --locked
PASS cargo build --workspace --release --locked
PASS cargo run -p meshdrive-storage --example local_demo --locked
PASS cargo run -p meshdrive-coordinator --example coordinator_demo --locked
PASS cargo test -p meshdrive-node --test node_integration --locked
PASS cargo test -p meshdrive-coordinator --lib replication::tests --locked
PASS cargo test -p meshdrive-coordinator --test distributed_cluster --locked
PASS cargo test -p meshdrive-coordinator --test hardening_phase_3_1 --locked
PASS git diff --check
PASS python3 deploy/demo.py --rf1
PASS python3 deploy/demo.py
PASS python3 deploy/demo.py --docker
```

The CI YAML parsed with read-only contents permission. Hosted Actions was not run. Mermaid 11.12.0 rendered all 36 README and documentation blocks to SVG in headless Edge, including the two above.

## I. Distributed demonstration

Each run used a coordinator and three independently authenticated nodes, as four native processes or four Compose services. The harness ran Compose config validation and image builds. Each fresh 9 MiB file produced three distinct generations, six confirmed rows and six physical .devchunk files. Each pair on different owners contained identical bytes. Downloads were compared directly with the source before restart, after restarting all four services, during an actual owner stop and after recovery. Equal byte strings have the following source SHA-256 values.

| Run | SHA-256 |
|---|---|
| native | `fcf42fb4fd8a48201eb05644957b619d8fca1c71799bb508cdda6997f619c00e` |
| docker | `326ea47712d30ae3b698c8bb3f7b227ac2c052ba84f93e60e8e0df00734dc8ce` |

In both runs duplicate uploads left six objects and the same placements. During the outage two generations were short of recent checks, zero were structurally short, and zero lacked an observed readable copy. All three had reduced domain diversity. Unique RF3 data returned 507 with two eligible nodes. All six copies verified after restart. The RF1 control rejected offline reuse with 503 and the download ended incomplete, then recovered after restarting its sole owner.

## J. Acceptance matrix

| # | Mandatory criterion | Result | Source | Evidence or limit |
|---|---|---|---|---|
| 1 | Distributed default replication factor is 2. | PASS | config.rs, services.rs | Phase 4 fixture boots with no override and reports 2 |
| 2 | Explicit RF1 development mode remains supported. | PASS | config.rs, deploy/demo.py | RF1 process demo and historical three-node test |
| 3 | Supported higher replication factors are validated. | PASS | api.rs, services.rs | Mixed-RF fixture stores RF3. Pure selection exercises RF5 |
| 4 | Invalid replication factors are rejected. | PASS | api.rs, core replication.rs | Conflicting headers, RF6, zero and deserialization bounds tests |
| 5 | Effective replication requirements are persisted. | PASS | metadata.rs, 0004 | Mixed RF1, RF2 and RF3 references queried after commit |
| 6 | Existing RF1 files are not falsely represented as RF2. | PASS | 0004, services.rs | Original file still reports RF1 after extension and restart |
| 7 | Replicas occupy distinct node identities. | PASS | replication.rs, 0004 | Distinct pair keys and inspected owners in both demos |
| 8 | Replicas share canonical generation identity. | PASS | services.rs, replication.rs | Migrated generation ID retained on three stores |
| 9 | Replicas share canonical payload bytes and digest. | PASS | services.rs, cluster.rs | Extension test reads identical envelopes and matches historical digest |
| 10 | Unconfirmed replicas do not count toward commit. | PASS | metadata.rs, 0004 | Invalid receipt, partial publication and manifest trigger tests |
| 11 | Placement is deterministic. | PASS | replication.rs | Rotations of duplicate candidate input yield identical decisions |
| 12 | Unhealthy nodes are excluded from new writes. | PASS | replication.rs | OFFLINE exclusion in eligibility test |
| 13 | Stale observations are excluded. | PASS | replication.rs | Stale timestamp rejection and health recovery tests |
| 14 | Draining and retired nodes are excluded. | PASS | replication.rs | DRAINING and RETIRED rejected for allocation. DRAINING read succeeds |
| 15 | Capacity requirements are enforced. | PASS | replication.rs | Exact boundary, quota checks and competing reservations |
| 16 | Existing generation destinations are not duplicated. | PASS | replication.rs, 0004 | Concurrent extensions leave three unique pairs |
| 17 | Failure-domain diversity is preferred. | PASS | replication.rs | Two distinct domains beat more capacity in one domain |
| 18 | Reduced failure-domain diversity is reported honestly. | PASS | replication.rs, deploy/demo.py | Both RF2 demos report three generations sharing one domain |
| 19 | Insufficient eligible destinations produce explicit failure. | PASS | error.rs, replication.rs | Unique RF3 with two eligible nodes returns 507 |
| 20 | Reservations are persisted. | PASS | 0004, replication.rs | File-backed restart tests recover all four outstanding cases |
| 21 | Reservation creation is transactional. | PASS | replication.rs | Exact capacity race permits one debit only |
| 22 | Concurrent reservations cannot overallocate coordinator-observed capacity. | PASS | metadata.rs, replication.rs | Concurrent 100-byte attempts against 100 available |
| 23 | Reservation accounting handles stale telemetry safely. | PASS | metadata.rs | Pre-reservation and pre-confirmation polls cannot restore bytes |
| 24 | Confirmation does not cause unsafe capacity release. | PASS | metadata.rs, replication.rs | Balance observed before and after confirmation |
| 25 | Accounting avoids inappropriate double counting. | PASS | metadata.rs | 100 minus 40 remains 60 after two 60-byte observations |
| 26 | Release and settlement are idempotent. | PASS | 0004, metadata.rs | Repeated abort and repeated poll assertions |
| 27 | Uncertain writes retain conservative accounting. | PASS | 0004, metadata.rs | Cancelled PUT after physical publication stays charged |
| 28 | Restart preserves reservation consistency. | PASS | metadata.rs, 0004 | Reopen with RESERVED, WRITING, CONFIRMED and UNCERTAIN |
| 29 | Stale owners cannot settle unrelated reservations. | PASS | replication.rs, 0004 | Foreign owner and post-recovery confirmation rejected |
| 30 | Existing manifests remain valid. | PASS | 0004, metadata.rs | Both historical fixture files reconstructed |
| 31 | Existing generation identities are preserved. | PASS | 0004, replication.rs | Historical UUID checked against physical filenames |
| 32 | New manifests satisfy their replication requirements. | PASS | metadata.rs, 0004 | RF2 and RF3 receipts and per-file requirements inspected |
| 33 | Partial replication cannot silently commit. | PASS | replication.rs, metadata.rs | One confirmation and one failed destination leave zero files |
| 34 | Database-level consistency protections are maintained. | PASS | 0004 | Direct invalid manifest insert and inconsistent upgrade rejected |
| 35 | Network I/O does not hold long SQLite write transactions. | PASS | replication.rs | Transaction review plus concurrent real-node publication and cancellation |
| 36 | Concurrent identical uploads preserve deduplication invariants. | PASS | services.rs, replication.rs | Two concurrent identical multi-chunk uploads leave four placements |
| 37 | Replica extension preserves existing committed files. | PASS | services.rs | Failed and successful RF1 extensions preserve original download |
| 38 | Lower-RF references do not weaken higher-RF protection. | PASS | replication.rs | Removing one receipt from shared RF1 and RF3 leaves one structural deficit |
| 39 | Ambiguous remote outcomes are handled conservatively. | PASS | cluster.rs, replication.rs | Lost body reconciled, wrong generation rejected, cancelled PUT uncertain |
| 40 | Cancellation cannot overwrite committed terminal states. | PASS | services.rs, metadata.rs | Cancellation suite and committed idempotency replay |
| 41 | Downloads can use alternative replicas. | PASS | replication.rs | Real surviving owner supplies bytes during injected faults |
| 42 | Corrupt replicas are rejected. | PASS | cluster.rs | Damaged physical copies rejected through exhaustion |
| 43 | Missing replicas trigger appropriate fallback. | PASS | replication.rs | Renamed physical file forces another owner |
| 44 | Unreachable replicas trigger appropriate fallback. | PASS | replication.rs | Refused connection and timeout both fall back |
| 45 | Fallback attempts are bounded. | PASS | replication.rs | Each candidate visited once, exhaustion test terminates, 32-owner admission limit |
| 46 | Whole-file integrity remains verified. | PASS | services.rs | Last-frame digest test, empty file and byte comparisons |
| 47 | Structural under-replication is detectable. | PASS | replication.rs | Shared generation below max target detected |
| 48 | Availability and confirmed durability are distinguished. | PASS | replication.rs | Outage leaves structural deficit zero and recent deficit positive |
| 49 | Unknown integrity states are reported honestly. | PASS | replication.rs | Historical receipt initially unknown despite healthy registration |
| 50 | Complete replica exhaustion produces meaningful failure. | PASS | services.rs | Unavailable status for total outage and corrupt counts for damaged copies |
| 51 | Node authentication remains enforced. | PASS | cluster.rs, node api.rs | Node HTTP authentication isolation and rejected credential tests |
| 52 | Node identity binding remains enforced. | PASS | cluster.rs | Wrong UUID injected during GET and replaced endpoint on PUT |
| 53 | Credential protection remains intact. | PASS | auth.rs, cluster.rs | Public and aliased secret rejection, redacted debug output |
| 54 | Endpoint and redirect protections remain intact. | PASS | cluster.rs | SSRF endpoint and redirect fault tests |
| 55 | Request and response limits remain bounded. | PASS | cluster.rs, services.rs | Short body, malformed headers, timeout and oversized response checks |
| 56 | Node-side quotas remain enforced. | PASS | node api.rs | Concurrent quota and restart integration test |
| 57 | Shutdown preserves authoritative operation ownership. | PASS | startup.rs, services.rs | Drain, cancelled driver, upload and download tests |
| 58 | Singleton ownership remains valid through shutdown. | PASS | lock.rs, startup.rs | Subprocess exclusion and pool close tests |
| 59 | No unsafe physical deletion is introduced. | PASS | metadata.rs | Logical delete regression and inspection of all new paths |
| 60 | No automatic repair or encryption is introduced prematurely. | PASS | services.rs, replication.rs | Explicit upload-only extension, physical development envelope checks |
| 61 | Phase 3 migration remains compatible. | PASS | 0004 | Actual Phase 3 schema and local payload test |
| 62 | Phase 4 RF1 migration preserves actual persisted data. | PASS | 0004 | Three historical migrations, stored RF1 object and interrupted write |
| 63 | Existing local development mode remains functional. | PASS | storage.rs, config.rs | Both local demos and mode-switch rejection |
| 64 | Native RF2 cluster demonstration passes. | PASS | deploy/demo.py | Native process run in section I |
| 65 | Docker RF2 cluster demonstration passes. | PASS | deploy/demo.py, deploy/compose.yaml | Compose run in section I |
| 66 | Actual physical replicas are independently inspected. | PASS | deploy/demo.py | Six physical files checked by generation and owner with equal bytes |
| 67 | Single-node outage retrieval succeeds. | PASS | deploy/demo.py | Real owner stopped, original file recovered in both modes |
| 68 | Restart persistence is verified. | PASS | deploy/demo.py | Four services restarted and placement set rechecked |
| 69 | Deduplication avoids unnecessary physical copies. | PASS | deploy/demo.py | Duplicate before and after restart leaves six files |
| 70 | Insufficient replication capacity is demonstrated. | PASS | deploy/demo.py | Unique data rejected with two eligible destinations for RF3 |
| 71 | Historical regression tests pass. | PASS | workspace tests | 78 historical tests pass with explicit RF1 coverage |
| 72 | New Phase 5 tests pass. | PASS | replication.rs, distributed_cluster.rs | Eleven additional test functions pass |
| 73 | Formatting passes. | PASS | rustfmt.toml | Locked toolchain formatting check |
| 74 | Locked workspace compilation passes. | PASS | Cargo.toml, Cargo.lock | Locked workspace check |
| 75 | Clippy passes with zero warnings. | PASS | .github/workflows/ci.yml | All-target Clippy with warnings denied |
| 76 | Debug build passes. | PASS | workspace | Locked debug build |
| 77 | Release build passes. | PASS | workspace | Locked release build |
| 78 | Historical demonstrations pass. | PASS | storage and coordinator examples, deploy/demo.py | Historical examples and RF1 process demo |
| 79 | CI configuration remains valid. | PASS | .github/workflows/ci.yml | YAML parsed locally and workflow commands exercised. Hosted run pending |
| 80 | Documentation matches implementation. | PASS | README.md, ADR 0015 | Reviewed command examples, API, state model and observed demo output |
| 81 | Mermaid diagrams render successfully. | PASS | README.md, docs | Every Mermaid block rendered to SVG |
| 82 | No known unresolved mandatory Phase 5 blocker remains. | PASS | Phase 5 changes | Final source review and verification below. Limitations in L |

## K. Independent audit findings

* The baseline lock reacquisition failure was consistent with brief descriptor inheritance during concurrent subprocess launch. Explicit unlock at the end of the lock lifetime preserves ownership through shutdown. Both process tests passed. The precise timing of the original failure was not proven.
* A valid but different digest header was initially treated as a malformed header. Matching owner-bound verification now distinguishes physical damage from inconclusive protocol evidence. Real file damage and malformed responses have separate regressions.
* The first RF1 outage rerun returned 500 for unreachable deduplication. The coordinator now distinguishes absence of an available verified source from a proven integrity failure. The integration test and RF1 demo require 503.
* The review tightened descriptor and ledger checks, protected remote manifest updates and allowed legitimate unreferenced pre-activation receipts during migration. It also aligned the owner enumeration and admission bounds, separated stale telemetry from explicit outages and prevented busy-poll cancellation from restoring headroom after a decrease.
* A forwarding proxy deliberately lost one real PUT receipt, supplied a wrong generation on another and suspended a third after publication. Only reconciled evidence committed. The two unresolved writes stayed charged. Cancellation after both confirmations left no manifest and retained reusable copies.

## L. Remaining limitations

Development payloads and HTTP are unencrypted. Use trusted isolated networks and disposable data. There is one coordinator, no automatic repair, no physical garbage collection and no background upgrade of RF1 files. Shared host or disk failure can affect every demo node. A poll cannot prove current integrity. Busy observations may temporarily understate capacity, and unresolved outcomes may hold space indefinitely. The 32-owner ceiling bounds repeated extension. The five-copy policy was tested in selection, with up to three real owners exercised. Hosted CI remains unexecuted for these changes.

## M. Repository inventory

New files contain the additive migration, replication implementation and unit tests, ADR 0015 and this report. Modified files cover the coordinator, protocol, integration tests, CI, native and Compose provisioning, README and design documentation. The node protocol and dependency lockfile required no change to the payload format or dependency graph.

## N. Git status at audit completion

Branch `main` remains at `259454afa6a09a06b9ab4ef67b39fb1e6a90eb03`. A live origin/main lookup matched it. No changes staged, committed or pushed for Phase 5. The review inventory follows.

```text
 M .github/workflows/ci.yml
 M README.md
 M crates/meshdrive-coordinator/src/api.rs
 M crates/meshdrive-coordinator/src/cluster.rs
 M crates/meshdrive-coordinator/src/config.rs
 M crates/meshdrive-coordinator/src/error.rs
 M crates/meshdrive-coordinator/src/lib.rs
 M crates/meshdrive-coordinator/src/lock.rs
 M crates/meshdrive-coordinator/src/metadata.rs
 M crates/meshdrive-coordinator/src/services.rs
 M crates/meshdrive-coordinator/src/startup.rs
 M crates/meshdrive-coordinator/src/storage.rs
 M crates/meshdrive-coordinator/tests/distributed_cluster.rs
 M crates/meshdrive-protocol/src/api.rs
 M crates/meshdrive-protocol/src/node.rs
 M deploy/demo.py
 M docs/adr/0014-remote-storage.md
 M docs/api/client-api.md
 M docs/api/node-protocol.md
 M docs/architecture/consistency-durability.md
 M docs/architecture/download-pipeline.md
 M docs/architecture/failure-model.md
 M docs/architecture/invariants.md
 M docs/architecture/metadata-model.md
 M docs/architecture/overview.md
 M docs/architecture/replication-placement.md
 M docs/architecture/upload-pipeline.md
 M docs/deployment/deployment-model.md
 M docs/development/environment.md
 M docs/index.md
 M docs/roadmap.md
 M docs/security/threat-model.md
 M docs/testing/test-strategy.md
?? crates/meshdrive-coordinator/migrations/0004_replication.sql
?? crates/meshdrive-coordinator/src/replication.rs
?? docs/adr/0015-replication.md
?? docs/phases/phase-05-report.md
```

Commit title

`Implemented replication, capacity-aware placement and replica failover`

## O. Phase 6 readiness

**READY FOR PHASE 6** for the stated development scope. The migration, deterministic reservation tests, authenticated fault injection and both real deployment checks passed. No Phase 6 work was started.
