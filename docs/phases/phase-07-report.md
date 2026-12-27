# MeshDrive Phase 7 engineering report

## A. Executive summary

Phase 7 is complete locally. The secure coordinator detects degraded generations, verifies sources, restores missing protection on other eligible nodes and checks replacements before crediting them. A node can drain while continuing to serve reads. Retirement requires explicit authorization and fresh evidence. Physical deletion is deferred.

## B. Initial audit and baseline

The checkout was clean on main at `c013050a44c1be5a20ce90d8b52aa179780b22ff`. A fetch confirmed the same origin/main. No applicable AGENTS.md was present. The [published Phase 6 CI run](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52015235882) succeeded. No hosted run exists for this uncommitted work.

The unchanged checkout passed all 99 tests, format, locked check, strict Clippy, debug and optimized builds, both Rust examples, diff check, historical RF1, historical native and Compose RF2, and secure native and Compose RF2. The dependency scan found the Chrono maintenance warning described below. The existing engine could fail over on reads and extend a generation on upload. It had no autonomous recovery queue. Its upload-owned ledger and evidence trigger ruled out an independent repair counter. Early cleanup designs assumed deletion fences the node protocol does not provide.

## C. Recovery failure model

SQLite, the coordinator host, key and administrator are trusted. Treat a node response as untrusted. Inspect recorded owners only. A receipt, a recent healthy poll, a physical digest and successful decryption establish different facts. The protection endpoint distinguishes available, verified, invalid, unknown and draining copies. The maximum RF of committed references controls repair. Offline peers remain recorded. A confirmed missing or damaged copy can trigger immediate evaluation. Ordinary outages wait for continuous grace, 300 seconds by default. Reducing grace can consume capacity for copies that later become excess.

When every recorded copy fails, the worker blocks. It has no means of deriving content from digests. NO_INTACT_RECORDED_SOURCE describes the current observations. Offline media, backups and delayed publications preclude a general declaration of permanent loss.

## D. Repair architecture

The singleton serving driver owns two bounded loops. Detection pages through 32 active generation IDs. The scheduler takes the oldest 64 eligible jobs as its candidate window and prioritizes a single verified survivor, then structural deficit, damage, sustained outage and drain. Due time and job ID break ties. The default policy admits one repair worker and one scrub worker. Each class accepts one to four workers. Network calls run outside writer transactions.

The generation stripe is shared with upload-driven extension. Recheck the live requirement, fetch recorded sources, verify identity, exact length, BLAKE3, format, associated data, tag and plaintext digest. Copy the original envelope without changing its nonce or generation. The placement engine chooses a distinct, healthy, fresh active destination, considering capacity and failure domains. Charge its actual encoded bytes in the common ledger. Check the PUT receipt or durable reconciliation, then authenticate a full readback. The final transaction recomputes the required and verified counts. An insufficient partial repair retains confirmed work and remains open.

## E. Database migration

Additive migration 0006 adds repair_jobs, repair_attempts, recovery_policy, scrub_progress, drains, node_health.outage_since and the protection view. The partial unique index one_live_repair fences duplicate work. Indexes support due claims, generation lookups and scrub scheduling. Triggers guard active destinations at dispatch, active owners at manifest commit and repair reservation ownership. A job links to a fresh internal upload owner for every attempt. Existing capacity_reservations identify destination and attempt. The client transfer API excludes these internal owners. No previous SQL migration changed.

Historical execution used persisted files. The Phase 3 and Phase 4 tests populate historical schemas and real local or remote payloads. A separate run built `be96b25` from a Git archive, created a plaintext RF2 cluster, then reopened it with the new debug binaries. Another used the saved Phase 6 release binaries to create encrypted RF2 state before switching to Phase 7. Both exercises retained three generations and six placements, repeated retrieval and deduplication after restart, then exercised an owner outage and recovery. Original download SHA-256 values were `4de5ebbbca89760162afa3d4cd024d4d18feec55fbce106e441880d236e3e6ae` and `d84b67300182852cc47df75dd6fdfe309ec9f0d55270560914236ee8d79343ed` respectively. The Phase 6 run also rejected missing and unrelated keys and recovered from the original backup. The switch harnesses were temporary local verification tools.

## F. Repair state machine

| State | Owner and transition |
|---|---|
| PENDING | Evaluation inserts once or updates the existing reason and priority. No debit yet. |
| RUNNING | The write gate and transaction claim an eligible row, register a unique ledger owner and increment attempts. Only the claim can finish it. |
| RETRY_WAIT | Transient error, partial attempt, timeout or interrupted claim. Retry eligibility persists. |
| BLOCKED | No usable source, bad integrity, authentication or identity problem, metadata conflict or insufficient capacity. Recheck after backoff. |
| COMPLETED | The final transaction sees the live requirement met by verified active durable owners. |
| CANCELLED | Obsolete waiting work or lost demand. Later incidents may create a new job. |

Backoff starts at ten seconds and doubles to one hour by default. It saturates without an attempt cutoff. Startup invalidates interrupted claims, closes unfinished ledger owners, releases undispatched debits and retains dispatched uncertainty. Confirmed copies remain. A failed final database transaction is also recovered before the next joined batch. See [the state diagrams](../architecture/recovery-repair.md).

## G. Integrity scrubbing

Every 60 seconds by default, rotate at most eight generations through a persisted scheduling checkpoint. Only a finished inspection increments the completed-check counter. Partial or negative evidence cannot certify other objects. Each attempt has a 120-second deadline. A generation has at most 32 confirmed owners. The secure coordinator checks exact bytes and AEAD. A successful node digest alone cannot validate content. A healthy return invalidates old positive evidence. Subsequent authenticated checks can restore it. Health uses the configured freshness threshold. Protection checks use the greater of that threshold and 300 seconds for integrity evidence.

## H. Node draining and retirement

ACTIVE can move to DRAINING. Active destination and commit checks exclude it while it remains readable. The detector computes deficits without counting draining copies. DELETE on the drain resource cancels the intent. POST on retirement rechecks the transition, current shared requirements, verified active peers since drain start and outstanding writes in one transaction. Conflict rolls the transition back. Retired nodes retain identity, credentials and physical files but cannot serve ordinary reads or receive new work. Full scans of dependencies at retirement can be expensive. Very large drains need a scrub cadence fast enough to keep evidence current.

## I. Reconciliation and physical cleanup

A pending PUT may finish after coordinator shutdown. An exact positive node verification syncs the file and its directory. The coordinator also authenticates the envelope. Adoption matches the attempt and descriptor, checks the owner bound and advances the capacity epoch. It offers no immediate free-space credit. Failed or negative checks retain the charge. Inactive generations or old attempts without a ledger may require operator investigation.

The orphan API pages through known metadata only. It distinguishes undispatched reservations, uncertain objects, repair and upload work, referenced and unreferenced objects and potential excess. These labels confer no deletion permission. An active reader can outlive logical deletion. Unrecorded payloads and objects newer than a restored snapshot cannot be reliably inventoried by this protocol. There is no physical garbage collector or remote object deletion route.

## J. Security and lifecycle review

Secure maintenance uses the existing private CA, TLS 1.3, per-node tokens, UUID checks, redirect rejection, endpoint validation and bounded responses. No key, plaintext or credential is written into a repair row. The API exposes safe classifications. The driver owns maintenance futures, with admission checks at batch and worker boundaries. Blocking authentication retains an operation guard and a transport permit even if the awaiting task disappears. Shutdown drops nested futures, waits for owned operations and closes SQLite before releasing the singleton. Actual process termination was tested during native drain. Other failure boundaries use deterministic interruption and transaction fixtures. These do not simulate disk power loss.

No new Cargo dependency or feature was required. The unchanged lock resolves SQLx 0.9.1, libsqlite3-sys 0.40.0, chacha20poly1305 0.11.0, tokio-rustls 0.26.6, rustls 0.23.48 and zeroize 1.9.2. Cargo tree confirms direct Chrono use in both daemons for timestamps. The [Chrono maintenance advisory](https://rustsec.org/advisories/RUSTSEC-2026-0543) has no fixed upgrade listed. Replacing both timestamp implementations and their compatibility contracts would be a separate migration. No advisory was suppressed.

## K. Implementation matrix

| Area | Initial state | Changes and resulting behavior | Evidence |
|---|---|---|---|
| Detection | Aggregate health | 0006 and replication/recovery.rs add indexed detection and policy | Query-plan and priority tests |
| Scheduling | No durable jobs | repair_jobs and repair_attempts link claims to ledger owners | Contention, obsolete work and stale claims |
| Data path | Upload extension | replication.rs shares placement, integrity and debit checking | TLS proxy and physical comparisons |
| Scrub | Explicit file verify | recovery.rs rotates persisted work, verifies and reschedules | Interrupted scrub and all-corrupt tests |
| Operations | Registry only | recovery_api.rs adds protected pages, drain and retirement | Native and Docker recovery exercises |
| Lifecycle | Poller and foreground guards | startup.rs and metadata.rs own loops and restart reconciliation | Lost acknowledgment and shutdown tests |
| Deployment | Secure failover smoke | demo.py adds repair, quotas, drain and isolated project names | Both process modes |
| CI and docs | Phase 6 checks | ci.yml adds targeted recovery suite and both demonstrations | Local execution, YAML and SVG checks |

## L. Verification evidence

Executed locally with Rust and Cargo 1.100.1, Python 3.15.3, OpenSSL 4.0.4, Docker 29.10.2 and Compose 5.8.1. Commands ran from the checkout. Targeted tests overlap the workspace total. No property cases are counted as separate tests.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Passed |
| `cargo check --workspace --locked` | Passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed, zero warnings |
| `cargo test --workspace --locked` | 109 passed, 0 failed, 0 ignored, including 27 distributed tests |
| `cargo build --workspace --locked` | Passed |
| `cargo build --workspace --release --locked` | Passed |
| `cargo run -p meshdrive-storage --example local_demo --locked` | Reconstruction verified, three new payloads and one reused reference |
| `cargo run -p meshdrive-coordinator --example coordinator_demo --locked` | Restart and shared content after logical deletion verified |
| `git diff --check` | Passed |
| `python3 deploy/demo.py --rf1` | Offline reuse rejected, recovery verified |
| `python3 deploy/demo.py --legacy` and `python3 deploy/demo.py --legacy --docker` | Historical RF2 restart, outage and recovery passed |
| `python3 deploy/demo.py` and `python3 deploy/demo.py --docker` | Secure RF2, physical inspection, outage, corruption and RF3 extension passed |
| `cargo test --locked -p meshdrive-coordinator recovery` | 11 passed including one existing health test |
| `python3 deploy/demo.py --recovery` and `python3 deploy/demo.py --docker --recovery` | See M |
| `cargo audit` via isolated cargo-audit 0.23.0 | 1,691 advisories, 278 dependencies, no reported vulnerabilities, one maintenance warning |
| `python3 deploy/render_mermaid.py /opt/microsoft/msedge/msedge /opt/antigravity-ide/resources/app/node_modules/mermaid/dist/mermaid.min.js` | 51 of 51 diagrams rendered to SVG |

## M. Distributed recovery demonstration

Both recovery modes used one coordinator and three independent authenticated node processes on the same host. The Docker run built service images, checked the four mounts, UIDs, environment and port bindings, and used separate persistent roots. Only the coordinator received the encryption key. Both rejected plaintext HTTP and unauthenticated recovery requests.

A 300,000-byte random file with 131,072-byte chunks produced three generations and six initial placements at RF2. The harness parsed the physical MDCH files and compared paired ciphertext. Stopping one owner left two affected generations. Downloads matched during the outage. After a three-second grace period the repair jobs confirmed two replacements, each byte-identical to the original. Active protection returned to two without the stopped owner. The returning node was rechecked and the excess was visible.

A separate 35,000-byte file left a spare destination. The demo reduced that node's actual quota to existing use and changed a tag on one owner. Scrubbing detected the damage. A CAPACITY block prevented a false success. Restoring quota allowed the worker to copy the authentic source. The bad bytes remained untouched. Moving a different object outside the visible namespace demonstrated missing-copy recovery.

The harness drained a spare, created a new file on the other nodes, cancelled the first drain and drained one of those required owners. The native run killed and restarted the coordinator during drain. Compose stopped and restarted the service. Both preserved intent, checked the replacement bytes, waited for retirement eligibility and compared the recovered files exactly.

| Final exercise | SHA-256 of the original byte-compared main file |
|---|---|
| Native | `82b46cac93d296c9310a0ce7f83eee0e613308121d019c302c81f582c9e58f7c` |
| Docker | `fb1f11258682fc19e4bf1f3066b2682149678e9e366e6b4601ccf38adcb93efc` |

An additional isolated native exercise stopped both owners of one generation. Recovery blocked without falsely marking the bytes corrupt. Both owners returned. A shared RF3 and RF1 generation prevented retirement on a three-node cluster until the RF3 reference was deleted. The RF1 file stayed readable. After the last logical deletion, the orphan report marked it unreferenced and all three physical copies remained. Invalid pagination and a DELETE request against the orphan route were rejected. Two concurrent duplicate uploads during a prolonged shortage ended with a single shared generation on three nodes. The first version of that last check reused an already extended generation, so a second run used a fresh two-owner generation.

## N. Acceptance matrix

The paths in each row use crate-relative module names. R means `meshdrive-coordinator/src/replication/recovery.rs`, P means `meshdrive-coordinator/src/replication.rs`, A means `meshdrive-coordinator/src/recovery_api.rs`, and M6 means `0006_recovery.sql`. The demonstration evidence in M comes from `deploy/demo.py` except the explicitly identified extra drill. The proxy, interrupted scrub and all-bad-source tests are in `tests/distributed_cluster.rs`. Limitations in P apply to all rows.

| # | Criterion | Result | Source and evidence |
|---|---|---|---|
| 1 | Structural under-replication is detected. | PASS | M6, R · concurrent_claim_and_restart_fence_old_worker created a referenced generation without owners, evaluated twice, raced two claims, restarted twice and rejected stale completion and debit. |
| 2 | Availability degradation is detected. | PASS | M6, R · policy_grace_priority_and_saturating_retry compared short and prolonged shortages. Both demos waited for automatic replacement after an owner stopped. |
| 3 | Integrity degradation is detected. | PASS | P, R · recovery_scrub_rejects_all_bad_sources_then_restores_shared_rf blocked both damaged copies. Restoring one authentic source permitted replacement. |
| 4 | Unknown integrity is reported accurately. | PASS | M6, A, P · Health staleness and unknown-observation tests plus the two-owner outage in M. No false corruption or fabricated source. |
| 5 | Temporary outages are distinguished from permanent loss. | PASS | M6, R · policy_grace_priority_and_saturating_retry compared short and prolonged shortages. Both demos waited for automatic replacement after an owner stopped. |
| 6 | Configurable outage grace periods function correctly. | PASS | M6, R · policy_grace_priority_and_saturating_retry compared short and prolonged shortages. Both demos waited for automatic replacement after an owner stopped. |
| 7 | Detection uses bounded database scans. | PASS | R, M6 · bounded_scan_uses_keyed_replica_lookup checked the query plan and 32-ID boundary on 35 generations. Scrub SQL limits a persisted rotation to eight. |
| 8 | Shared-generation protection requirements remain accurate. | PASS | M6, A · Shared RF2 and RF1 test and RF3 drain drill in M. Removing the higher reference reduced the target while preserving the lower reference. |
| 9 | Corrupt replicas are excluded from valid source selection. | PASS | P, R · recovery_scrub_rejects_all_bad_sources_then_restores_shared_rf blocked both damaged copies. Restoring one authentic source permitted replacement. |
| 10 | Missing replicas are classified conservatively. | PASS | P, R · M moved an object from a confirmed placement. A verified peer supplied replacement bytes. Negative uncertain probes stayed charged in the restart test. |
| 11 | Repair jobs persist in SQLite. | PASS | M6, R · concurrent_claim_and_restart_fence_old_worker created a referenced generation without owners, evaluated twice, raced two claims, restarted twice and rejected stale completion and debit. |
| 12 | Duplicate conflicting jobs are prevented. | PASS | M6, R · concurrent_claim_and_restart_fence_old_worker created a referenced generation without owners, evaluated twice, raced two claims, restarted twice and rejected stale completion and debit. |
| 13 | Job claims are transactional. | PASS | M6, R · concurrent_claim_and_restart_fence_old_worker created a referenced generation without owners, evaluated twice, raced two claims, restarted twice and rejected stale completion and debit. |
| 14 | Stale workers are fenced. | PASS | M6, R · concurrent_claim_and_restart_fence_old_worker created a referenced generation without owners, evaluated twice, raced two claims, restarted twice and rejected stale completion and debit. |
| 15 | Job priorities are deterministic. | PASS | R · Priority policy test and two-job claim ordering in confirmation_survives_interrupted_job_and_insufficient_rf. |
| 16 | Retry scheduling persists across restart. | PASS | R · Blocked job survived reconciliation, stayed ineligible until due and was reclaimed. Retry test checked saturation at the maximum counter. |
| 17 | Backoff is bounded. | PASS | R · Blocked job survived reconciliation, stayed ineligible until due and was reclaimed. Retry test checked saturation at the maximum counter. |
| 18 | Blocked jobs are reported accurately. | PASS | R · Blocked job survived reconciliation, stayed ineligible until due and was reclaimed. Retry test checked saturation at the maximum counter. |
| 19 | Obsolete jobs are handled safely. | PASS | R · The contention fixture removed live references during an attempt and observed CANCELLED. Shared RF drill confirmed reassessment. |
| 20 | Job completion requires authoritative evidence. | PASS | R, M6 · Interrupted confirmation test retained one durable receipt at RF2 and refused completion. Quota block in M also failed closed. |
| 21 | Repair uses recorded authoritative source placements. | PASS | P, R, crypto.rs · All-corrupt source test, forged outer-digest regression and authenticated readback. Repair uses the same read_one checks on recorded owners. |
| 22 | Physical source integrity is verified. | PASS | P, R, crypto.rs · All-corrupt source test, forged outer-digest regression and authenticated readback. Repair uses the same read_one checks on recorded owners. |
| 23 | Cryptographic source authenticity is verified. | PASS | P, R, crypto.rs · All-corrupt source test, forged outer-digest regression and authenticated readback. Repair uses the same read_one checks on recorded owners. |
| 24 | Canonical ciphertext is preserved. | PASS | P, R, demo.py · M opened replacement files by the original generation ID and compared complete bytes, including header, nonce and tag. |
| 25 | Generation identity is preserved. | PASS | P, R, demo.py · M opened replacement files by the original generation ID and compared complete bytes, including header, nonce and tag. |
| 26 | Repair destinations are eligible. | PASS | P · placement_permutation_capacity_domains_and_distinct_identity and eligibility_rechecked_before_debit passed. Physical owner and spare checks in M. |
| 27 | Distinct node identities are enforced. | PASS | P · placement_permutation_capacity_domains_and_distinct_identity and eligibility_rechecked_before_debit passed. Physical owner and spare checks in M. |
| 28 | Failure-domain preference is preserved. | PASS | P · placement_permutation_capacity_domains_and_distinct_identity and eligibility_rechecked_before_debit passed. Physical owner and spare checks in M. |
| 29 | Repair uses existing transactional reservations. | PASS | P, M6, R · foreground_and_repair_contend_for_same_debit allowed one 100-byte reservation. Real node quota shrink and concurrent admission tests passed. |
| 30 | Repair and uploads cannot overallocate observed capacity. | PASS | P, M6, R · foreground_and_repair_contend_for_same_debit allowed one 100-byte reservation. Real node quota shrink and concurrent admission tests passed. |
| 31 | Durable replacement receipts are validated. | PASS | P, R, metadata.rs · Interrupted TLS proxy PUT left a charge through restart and failed durable verification. Valid evidence adopted the same placement without a second debit. |
| 32 | Uncertain writes remain conservatively accounted for. | PASS | P, R, metadata.rs · Interrupted TLS proxy PUT left a charge through restart and failed durable verification. Valid evidence adopted the same placement without a second debit. |
| 33 | Required redundancy is restored when resources permit. | PASS | M6, R, demo.py · M confirmed durable replacements, restarted the coordinator, verified the active target and reconstructed exact bytes. |
| 34 | Partial repair cannot falsely report success. | PASS | R, M6 · Interrupted confirmation test retained one durable receipt at RF2 and refused completion. Quota block in M also failed closed. |
| 35 | Concurrent repair and deduplication preserve invariants. | PASS | P, R · Shared stripe review, simultaneous ledger competition and concurrent duplicate uploads during prolonged shortage in M. No duplicate placement. |
| 36 | Background scrubbing is bounded. | PASS | R, M6 · bounded_scan_uses_keyed_replica_lookup checked the query plan and 32-ID boundary on 35 generations. Scrub SQL limits a persisted rotation to eight. |
| 37 | Scrub progress is restart-safe. | PASS | R, startup.rs · Completed scrub progress survived reopening. The paused GET test retained a scheduled but incomplete checkpoint. |
| 38 | Missing objects can trigger repair. | PASS | P, R · M moved an object from a confirmed placement. A verified peer supplied replacement bytes. Negative uncertain probes stayed charged in the restart test. |
| 39 | Corrupted objects can trigger repair. | PASS | P, R · recovery_scrub_rejects_all_bad_sources_then_restores_shared_rf blocked both damaged copies. Restoring one authentic source permitted replacement. |
| 40 | Scrubbing distinguishes physical and cryptographic verification. | PASS | P, cluster.rs, crypto.rs · The forged descriptor passed the outer digest and failed authentication. The proxy also required durable node evidence before adoption. |
| 41 | Unavailable nodes do not produce false corruption claims. | PASS | M6, A, P · Health staleness and unknown-observation tests plus the two-owner outage in M. No false corruption or fabricated source. |
| 42 | Interrupted repair jobs recover safely. | PASS | P, R, metadata.rs · Interrupted TLS proxy PUT left a charge through restart and failed durable verification. Valid evidence adopted the same placement without a second debit. |
| 43 | Confirmed replacements survive restart. | PASS | M6, R, demo.py · M confirmed durable replacements, restarted the coordinator, verified the active target and reconstructed exact bytes. |
| 44 | Stale repair claims cannot overwrite newer state. | PASS | M6, R · concurrent_claim_and_restart_fence_old_worker created a referenced generation without owners, evaluated twice, raced two claims, restarted twice and rejected stale completion and debit. |
| 45 | Reconciliation is idempotent. | PASS | P, R, metadata.rs · Interrupted TLS proxy PUT left a charge through restart and failed durable verification. Valid evidence adopted the same placement without a second debit. |
| 46 | Returning nodes are validated. | PASS | metadata.rs, M6, A · Both demos waited for three verified active copies after owner return and checked excess counts. |
| 47 | Excess replicas are reported honestly. | PASS | metadata.rs, M6, A · Both demos waited for three verified active copies after owner return and checked excess counts. |
| 48 | Complete source unavailability is handled safely. | PASS | M6, A, P · Health staleness and unknown-observation tests plus the two-owner outage in M. No false corruption or fabricated source. |
| 49 | Irrecoverable data is not falsely reconstructed. | PASS | P, R · All recorded sources were physically damaged in the shared RF test. No destination object was published until authentic bytes were restored. |
| 50 | Foreground operations remain bounded during background work. | PASS | R, P · Verified foreground reads during a suspended repair and bounded all worker settings. Invalid policy tests rejected unbounded values. No throughput guarantee. |
| 51 | Draining nodes receive no new placements. | PASS | P, M6, demo.py · A new upload during drain avoided the draining spare. Existing downloads succeeded during the second drain. |
| 52 | Valid existing reads from draining nodes remain supported. | PASS | P, M6, demo.py · A new upload during drain avoided the draining spare. Existing downloads succeeded during the second drain. |
| 53 | Drain operations schedule necessary replacements. | PASS | M6, A, R · M restarted during drain, confirmed the new physical owner and required fresh active peer checks before retirement. |
| 54 | Drain completion requires sufficient protection. | PASS | M6, A, R · M restarted during drain, confirmed the new physical owner and required fresh active peer checks before retirement. |
| 55 | Insufficient capacity blocks unsafe drain completion. | PASS | A, R · RF3 drain on three nodes blocked on capacity and returned conflict on retirement. Retirement from ACTIVE was also rejected. |
| 56 | Drain state survives restart. | PASS | M6, A, R · M restarted during drain, confirmed the new physical owner and required fresh active peer checks before retirement. |
| 57 | Unsafe retirement is rejected. | PASS | A, R · RF3 drain on three nodes blocked on capacity and returned conflict on retirement. Retirement from ACTIVE was also rejected. |
| 58 | Safe retirement is explicitly authorized. | PASS | A, P, M6 · Explicit admin retirement succeeded after drain. Active-only selection, dispatch and commit gates were inspected. Retired owners were excluded on final download. |
| 59 | Retired nodes receive no new placements. | PASS | A, P, M6 · Explicit admin retirement succeeded after drain. Active-only selection, dispatch and commit gates were inspected. Retired owners were excluded on final download. |
| 60 | Shared-generation protection remains intact during draining. | PASS | M6, A · Shared RF2 and RF1 test and RF3 drain drill in M. Removing the higher reference reduced the target while preserving the lower reference. |
| 61 | Logical deletion preserves shared referenced data. | PASS | M6, A, services.rs · Interrupted publication, abort before dispatch, reference removal and active download tests passed. No physical cleanup worker or node DELETE handler exists. |
| 62 | Active uploads are protected from cleanup. | PASS | M6, A, services.rs · Interrupted publication, abort before dispatch, reference removal and active download tests passed. No physical cleanup worker or node DELETE handler exists. |
| 63 | Active repairs are protected from cleanup. | PASS | M6, A, services.rs · Interrupted publication, abort before dispatch, reference removal and active download tests passed. No physical cleanup worker or node DELETE handler exists. |
| 64 | Active reads and verification are protected from cleanup. | PASS | M6, A, services.rs · Interrupted publication, abort before dispatch, reference removal and active download tests passed. No physical cleanup worker or node DELETE handler exists. |
| 65 | Uncertain writes are not treated as safely deletable. | PASS | M6, A, services.rs · Interrupted publication, abort before dispatch, reference removal and active download tests passed. No physical cleanup worker or node DELETE handler exists. |
| 66 | Orphan classifications are explicit. | PASS | A, node/api.rs · Extra drill observed UNREFERENCED, rejected orphan DELETE and found all physical copies intact. Physical collection is deferred. |
| 67 | Physical deletion is either demonstrably safe or remains disabled. | PASS | A, node/api.rs · Extra drill observed UNREFERENCED, rejected orphan DELETE and found all physical copies intact. Physical collection is deferred. |
| 68 | No unsafe overwrite or destructive shortcut is introduced. | PASS | storage/store.rs, P · Concurrent conflicting writes retained a single winner. Damaged object remained unchanged after replacement elsewhere. |
| 69 | XChaCha20-Poly1305 guarantees remain intact. | PASS | crypto.rs, config.rs, cluster.rs · Appendix A.1, context mutation, forged descriptor, mode rejection and TLS policy tests passed. |
| 70 | Repair never publishes plaintext in secure mode. | PASS | P, R, demo.py · M opened replacement files by the original generation ID and compared complete bytes, including header, nonce and tag. |
| 71 | Storage nodes never receive encryption keys. | PASS | deploy/demo.py, M6, A · Inspected Docker mounts, environments, schema and safe error fields. Repair rows store IDs and classifications. No secret fields or plaintext staging. |
| 72 | TLS certificate validation remains enforced. | PASS | cluster.rs, node/auth.rs · Real TLS policy tests rejected wrong SAN, trust, expiry, purpose, token and UUID. Both demos used private trust. |
| 73 | Node authentication remains enforced. | PASS | cluster.rs, node/auth.rs · Real TLS policy tests rejected wrong SAN, trust, expiry, purpose, token and UUID. Both demos used private trust. |
| 74 | Node identity binding remains enforced. | PASS | cluster.rs, node/auth.rs · Real TLS policy tests rejected wrong SAN, trust, expiry, purpose, token and UUID. Both demos used private trust. |
| 75 | No plaintext downgrade is introduced. | PASS | crypto.rs, config.rs, cluster.rs · Appendix A.1, context mutation, forged descriptor, mode rejection and TLS policy tests passed. |
| 76 | Secrets are excluded from repair metadata and logs. | PASS | deploy/demo.py, M6, A · Inspected Docker mounts, environments, schema and safe error fields. Repair rows store IDs and classifications. No secret fields or plaintext staging. |
| 77 | Malformed responses remain bounded. | PASS | cluster.rs, P · Malformed receipt, oversized response, timeout and fallback regressions exercised the same bounded client. |
| 78 | Existing cryptographic and TLS regression tests pass. | PASS | crypto.rs, config.rs, cluster.rs · Appendix A.1, context mutation, forged descriptor, mode rejection and TLS policy tests passed. |
| 79 | Repair workers integrate with coordinator shutdown. | PASS | startup.rs, lock.rs, R · Paused scrub GET, interrupted replacement PUT, cancelled driver, serialized admission, pool close and singleton tests passed. |
| 80 | Background work cannot bypass closed admission. | PASS | startup.rs, lock.rs, R · Paused scrub GET, interrupted replacement PUT, cancelled driver, serialized admission, pool close and singleton tests passed. |
| 81 | Singleton ownership remains safe. | PASS | startup.rs, lock.rs, R · Paused scrub GET, interrupted replacement PUT, cancelled driver, serialized admission, pool close and singleton tests passed. |
| 82 | Cancellation preserves authoritative state. | PASS | startup.rs, lock.rs, R · Paused scrub GET, interrupted replacement PUT, cancelled driver, serialized admission, pool close and singleton tests passed. |
| 83 | Historical Phase 3 data remains accessible. | PASS | metadata.rs, M6 · phase_three_upgrade_keeps_local_identity_and_rejects_mode_switch used original schema and persisted content. |
| 84 | Historical Phase 4 RF1 data remains accessible. | PASS | metadata.rs, M6 · phase_four_real_payload_migration_and_concurrent_extension reopened a genuine RF1 placement. |
| 85 | Historical Phase 5 RF2 data remains accessible. | PASS | M6, metadata.rs · Historical binary handoffs and exact persisted-file checks recorded in E. |
| 86 | Phase 6 encrypted data remains accessible. | PASS | M6, metadata.rs · Historical binary handoffs and exact persisted-file checks recorded in E. |
| 87 | Existing migrations remain unchanged. | PASS | coordinator/migrations · Git inventory shows only additive 0006. All historical reopen and interrupted-ledger cases passed. |
| 88 | New migrations preserve authoritative metadata. | PASS | coordinator/migrations · Git inventory shows only additive 0006. All historical reopen and interrupted-ledger cases passed. |
| 89 | Native secure recovery demonstration passes. | PASS | deploy/demo.py · Both native and Compose RF2 runs in M compared physical replacement ciphertext and downloaded during a real outage. |
| 90 | Docker secure recovery demonstration passes. | PASS | deploy/demo.py · Both native and Compose RF2 runs in M compared physical replacement ciphertext and downloaded during a real outage. |
| 91 | Actual automatic replacement is physically verified. | PASS | deploy/demo.py · Both native and Compose RF2 runs in M compared physical replacement ciphertext and downloaded during a real outage. |
| 92 | Actual node-outage retrieval succeeds. | PASS | deploy/demo.py · Both native and Compose RF2 runs in M compared physical replacement ciphertext and downloaded during a real outage. |
| 93 | Restart persistence is demonstrated. | PASS | deploy/demo.py · Quota exhaustion blocked repair of a deliberately changed tag. Recovery resumed, replaced missing bytes and survived drain restart and retirement. |
| 94 | Corruption detection and repair are demonstrated. | PASS | deploy/demo.py · Quota exhaustion blocked repair of a deliberately changed tag. Recovery resumed, replaced missing bytes and survived drain restart and retirement. |
| 95 | Insufficient-capacity recovery is demonstrated. | PASS | deploy/demo.py · Quota exhaustion blocked repair of a deliberately changed tag. Recovery resumed, replaced missing bytes and survived drain restart and retirement. |
| 96 | Safe drain behavior is demonstrated. | PASS | deploy/demo.py · Quota exhaustion blocked repair of a deliberately changed tag. Recovery resumed, replaced missing bytes and survived drain restart and retirement. |
| 97 | Historical regression tests pass. | PASS | Workspace tests · 99 baseline tests and ten additional tests passed. Targeted recovery filter also includes one historical health test. |
| 98 | New Phase 7 tests pass. | PASS | Workspace tests · 99 baseline tests and ten additional tests passed. Targeted recovery filter also includes one historical health test. |
| 99 | Formatting and locked compilation pass. | PASS | Workspace manifests, ci.yml · Format, locked check, strict Clippy and both locked builds passed in L. |
| 100 | Clippy passes with zero warnings. | PASS | Workspace manifests, ci.yml · Format, locked check, strict Clippy and both locked builds passed in L. |
| 101 | Debug and release builds pass. | PASS | Workspace manifests, ci.yml · Format, locked check, strict Clippy and both locked builds passed in L. |
| 102 | Historical demonstrations pass. | PASS | deploy/demo.py, Rust examples · Both examples, development RF1, legacy RF2 and encrypted RF2 passed in L. |
| 103 | Dependency advisory review is completed. | PASS | Cargo.lock · Baseline and final RustSec scans executed. One unmaintained package is documented in J. |
| 104 | Documentation matches actual implementation. | PASS | README, docs, deploy/render_mermaid.py · Compared endpoint examples and behavior with M and rendered every Mermaid block to SVG. |
| 105 | Mermaid diagrams render successfully. | PASS | README, docs, deploy/render_mermaid.py · Compared endpoint examples and behavior with M and rendered every Mermaid block to SVG. |
| 106 | No known unresolved critical or high-severity defect remains. | PASS | Sections B through O · Reviewed migration, reservations, interruption, source verification, operations and final execution logs. No known high or critical defect or outstanding mandatory gate. See P for scope. |
| 107 | No mandatory Phase 7 requirement remains unverified. | PASS | Sections B through O · Reviewed migration, reservations, interruption, source verification, operations and final execution logs. No known high or critical defect or outstanding mandatory gate. See P for scope. |
| 108 | Phase 8 has not started. | PASS | Repository inventory Q · No CLI or later-phase implementation added. |

## O. Final audit findings

- A join through the historical durable view caused SQLite to materialize the entire replica set for a single-generation lookup. Replaced it with a generation-keyed join and correlated receipt check. The query plan and 32-row page boundary have a regression test.
- An earlier recovery path could have credited an uncertain write using only authenticated readable bytes. A visible hard link can precede directory sync. Require both the node's durable verification and coordinator-side authentication. The TLS proxy now withholds the PUT acknowledgment and rejects the later verification before allowing it. The reservation stays charged until both checks succeed.
- A drain could race upload evidence, dispatch or retirement based on old positives. Added active-owner checks at dispatch and commit and required post-drain evidence in the retirement transaction. The integration exercises cover drain cancellation, new placements, restart and insufficient capacity.
- Rotating only completed scrubs could let a slow generation monopolize the next batch. Scheduling and completion are persisted separately. The paused scrub test checks interruption, shutdown and reopening without false completion.
- Synchronous authentication could burden Tokio workers during repair. Full-chunk authentication in the shared replica reader now runs as a tracked blocking child with an owned permit. The cancellation and singleton suites passed.
- The first full verification attempt hit an invalid Docker image name generated from a temporary directory containing adjacent punctuation. A unique hexadecimal project identifier now scopes Compose operations and cleanup. Recreated the failing directory name and checked the four generated image references. The complete rerun passed.

This is an engineering self-review. The evidence covers the listed fault boundaries and normal operating assumptions. It cannot establish absence of undiscovered defects.

## P. Remaining limitations

One trusted coordinator handles plaintext and all metadata. There is no coordinator high availability. Losing its encryption key or authoritative metadata can strand every copy. Online rotation is deferred. There must be an authentic surviving source and enough eligible capacity. A missing final copy cannot be reconstructed. Co-located containers share a failure domain. No automated deletion or in-place correction is enabled. Excess copies, uncertain attempts and historical owners can consume space or eventually reach the 32-owner bound. Repeated failures retain history. Cluster-wide summaries and final retirement validation can cost more than incremental background pages. Scheduling and grace periods mean recovery is eventual.

No hosted CI run for Phase 7, independent hardware failure test, exhaustive process-kill matrix, power-loss simulation, formal benchmark or external professional security certification was performed. The native drain exercised a process kill. Deterministic tests cover shutdown during scrub and publication, interrupted reservations and interruption after confirmation. The advisory warning in J remains.

## Q. Repository inventory

Added migration 0006, the recovery module, authenticated maintenance handlers, ADR 0017 and this report. Modified coordinator configuration, metadata, lifecycle, placement, the protocol cluster summary, integration tests, deployment harness, workflow and documentation. The node and immutable store implementations are unchanged. No Cargo manifest or lockfile changed.

## R. Git status

The local main branch and remote main were both at `c013050a44c1be5a20ce90d8b52aa179780b22ff`. There were 30 modified and five untracked files. No staged changes, commits or pushes. The inventory below records paths at review time.

```text
 M .github/workflows/ci.yml
 M README.md
 M crates/meshdrive-coordinator/src/api.rs
 M crates/meshdrive-coordinator/src/cluster.rs
 M crates/meshdrive-coordinator/src/config.rs
 M crates/meshdrive-coordinator/src/lib.rs
 M crates/meshdrive-coordinator/src/metadata.rs
 M crates/meshdrive-coordinator/src/replication.rs
 M crates/meshdrive-coordinator/src/services.rs
 M crates/meshdrive-coordinator/src/startup.rs
 M crates/meshdrive-coordinator/tests/distributed_cluster.rs
 M crates/meshdrive-protocol/src/node.rs
 M deploy/demo.py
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
 M docs/index.md
 M docs/roadmap.md
 M docs/security/secure-cluster.md
 M docs/security/threat-model.md
 M docs/testing/test-strategy.md
?? crates/meshdrive-coordinator/migrations/0006_recovery.sql
?? crates/meshdrive-coordinator/src/recovery_api.rs
?? crates/meshdrive-coordinator/src/replication/recovery.rs
?? docs/adr/0017-automatic-recovery.md
?? docs/phases/phase-07-report.md
```

## S. Phase 8 readiness

**READY FOR PHASE 8.** The tested recovery API, persistent jobs, verified replacements and conservative cleanup boundary provide a basis for client work. Phase 8 has not started.
