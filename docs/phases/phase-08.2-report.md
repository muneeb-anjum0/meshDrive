# Phase 8.2 dependency and CI maintenance

## Scope and starting point

Review the Chrono warning and remove the deprecated checkout runtime while keeping the storage engine and its interfaces stable. The working tree was clean on `main` at `4b14ed2`, “Corrected database concurrency and repair transaction consistency”. The origin was `muneeb-anjum0/meshDrive`. Rust and Cargo both reported 1.100.1.

GitHub confirmed that [run 52137881579](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52137881579) succeeded on that commit. Its job took 6 minutes 22 seconds. The log identifies runner 2.338.2 and says checkout v4 targeted Node 20 and was forced onto Node 24. This resolves the pending hosted status recorded when the Phase 8.1 report was written. The new workflow still needs its own hosted run.

The README, architecture, ADRs, development, testing and deployment notes and reports through 8.1 agree on the relevant boundaries. The coordinator owns SQLite and repair decisions, nodes supply capacity observations, and the CLI uses the SDK. Phase 6 introduced the secure format, Phase 7 added recovery and Phase 8 added client workflows. The Phase 8.1 retirement and repair checks remain in place. The cause of the historical SQLx diagnostic remains uncertain. CI also runs a ninth scenario, legacy replication on Compose, beyond the eight listed in the brief.

## Locked dependencies

The seven workspace packages use edition 2024 and resolver 3. The 290 lock entries include Tokio 1.54.1, Axum 0.8.9, Reqwest 0.12.28, SQLx 0.9.1, Serde 1.0.230, BLAKE3 1.8.9 and chacha20poly1305 0.11.0. The toolchain pin, all manifests and the full lockfile are unchanged. No packages were added, removed or upgraded.

Both `cargo tree --workspace --locked -i chrono` and its `-e features` variant resolve one Chrono 0.4.45. The workspace declares 0.4 with defaults disabled. Coordinator and node each depend on it directly. Coordinator tests also reach it through the node dev dependency. No external parent pulls it in. SQLx has no Chrono feature enabled.

The requested features are `clock`, `std` and `serde`. The resolved graph also includes `now`, `iana-time-zone`, `winapi`, `windows-link` and `alloc`. The call sites need UTC time, formatting and parsing. They do not use Chrono's local timezone or Serde adapters.

## Decision

[RustSec RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) classifies all versions as unmaintained. It lists no patched version. This is an informational maintenance warning. It establishes no exploit.

1. **Compatible update.** The [0.4.45 release notes](https://github.com/chronotope/chrono/releases/tag/v0.4.45) cover timezone fixes. Cargo also found 0.4.46, with minimum Rust 1.62. Its [crate documentation](https://docs.rs/chrono/0.4.46/chrono/) explicitly confirms deprecation, consistent with [upstream discussion](https://github.com/chronotope/chrono/issues/1768). Neither resolves the advisory.
2. **Features.** Narrowing to UTC support and dropping Serde could reduce features. The advisory covers the crate regardless of features. Changing platform dependencies would leave the same warning.
3. **Parent upgrade.** There is no third-party dependency to upgrade for this purpose.
4. **Replacement.** Standard library clocks lack an RFC 3339 codec. Both [time](https://docs.rs/time/latest/time/format_description/well_known/struct.Rfc3339.html) and [Jiff](https://docs.rs/jiff/latest/jiff/struct.Timestamp.html) are candidates. Neither is already locked. A migration would need to reproduce fractional grouping, numeric UTC offsets and parser acceptance including offset and leap-second inputs. Equivalent instants alone do not guarantee identical stored strings or sort order.
5. **Retain 0.4.45.** Keep the existing codec and visible warning for this maintenance phase. Plan a dedicated migration with historical fixtures and comparisons of accepted and rejected inputs before switching. No advisory was ignored.

## Timestamp compatibility

| Source | Existing contract |
| --- | --- |
| Node `src/capacity.rs`, coordinator `cluster.rs` and `services.rs` | Capacity observations use RFC 3339. The coordinator parses the value. Freshness checks measure signed age against the stale limit and allow at most one second ahead. Upload deadlines use Tokio Instant. |
| Coordinator `metadata.rs` | UTC wall time supplies file, upload, node and claim timestamps. Claim expiry adds seconds and parses stored timestamps with offsets. File lists order by creation text then file ID. |
| Coordinator `replication.rs`, `replication/recovery.rs` and `recovery_api.rs` | Replica observations, verification and lifecycle updates use UTC text. SQLite uses julianday and unixepoch for freshness and grace calculations. Drain start uses a real Julian date. Job creation, due times and completion use integer epoch seconds. Retry delays and priority, due and job ID ordering stay intact. |
| Protocol `api.rs`, `node.rs` and `recovery.rs` | File and transfer timestamps, node last-seen and capacity observations use strings or optional strings. Repair times are integers or optional integers. The SDK and CLI keep the existing representations. |

The [locked formatter](https://docs.rs/chrono/0.4.45/src/chrono/datetime/mod.rs.html) uses AutoSi with a numeric UTC offset. Generated values end in `+00:00` and have 0, 3, 6 or 9 fractional digits. The distributed cluster test also writes this format. No parser, writer, migration, reservation reconciliation or scheduling code changed. Compatibility follows from identical code and dependency resolution. The suite exercises stale claims, restart, health, repair and draining. No new time regression test was needed or added.

## Workflow

The only workflow is `.github/workflows/ci.yml`. Checkout moved from v4 to [v7.0.1](https://github.com/actions/checkout/releases/tag/v7.0.1), pinned to commit `3d3c42e5aac5ba805825da76410c181273ba90b1` verified via GitHub. Its [manifest](https://github.com/actions/checkout/blob/v7.0.1/action.yml) selects Node 24. The [runner requirements](https://github.com/actions/checkout/tree/v7.0.1#whats-new) specify 2.327.1 for Node 24. The prior [hosted Ubuntu runner](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) exceeds that minimum. The workflow has no authenticated Git operations inside container actions and uses neither pull_request_target nor workflow_run.

[dtolnay/rust-toolchain@master](https://github.com/dtolnay/rust-toolchain/blob/master/action.yml) is composite. [Swatinem/rust-cache@v2](https://github.com/Swatinem/rust-cache/blob/v2/action.yml) uses Node 24. Their references and default cache settings remain unchanged. YAML parsing counted 21 steps. Substituting the old checkout reference restored the exact baseline bytes in memory. Push and pull request filters for main, read-only contents, ubuntu-latest, the 35-minute limit, Rust 1.100.1 with rustfmt and Clippy, and every verification stage remain intact.

## Local verification

| Command or check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS |
| `cargo check --workspace --locked` | PASS |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo test --workspace --locked` | PASS, 120 passed, 0 failed, 0 ignored. Phase 8.1 recorded 120. |
| `cargo build --workspace --locked` | PASS |
| `cargo build --workspace --release --locked` | PASS |
| Locked storage local_demo and coordinator coordinator_demo | Both passed |
| Locked coordinator filters `crypto::tests` and `recovery` | 5 and 12 passed respectively, already counted above |
| `python3 -m py_compile deploy/demo.py` | PASS |
| `python3 deploy/test_cli.py -v` | PASS, 15 of 15 |
| `python3 deploy/render_mermaid.py` with headless Edge and Mermaid 11.12.0 | 59 of 59 rendered to SVG |

The initial `cargo audit --version` and `cargo audit` could not find the subcommand. I installed CI's cargo-audit 0.23.0 with `--locked` in a temporary prefix and reran both. The baseline and final scans used the same unchanged lockfile. Each loaded 1,695 advisories, scanned 290 packages and reported zero known vulnerabilities and one unmaintained warning for Chrono 0.4.45. The final command exited successfully. This scan covers published advisories only.

## Files for review

- `.github/workflows/ci.yml` pins checkout.
- `docs/development/environment.md` explains local audit setup and checkout updates.
- `docs/index.md` links the two corrective reports.
- `docs/phases/phase-08.2-report.md` records decisions and evidence.

README and architecture instructions still apply. No product, test, schema, deployment script or toolchain changes were required.

## Deployment verification

Each row ran `python3 deploy/demo.py` with the listed options. The last row is the extra CI case.

| Options | Deployment | Integrity | Foreign keys |
| --- | --- | --- | --- |
| Native default | PASS | PASS | PASS |
| --recovery | PASS | PASS | PASS |
| --cli | PASS | PASS | PASS |
| --docker | PASS | PASS | PASS |
| --docker --recovery | PASS | PASS | PASS |
| --docker --cli | PASS | PASS | PASS |
| --rf1 | PASS | PASS | PASS |
| --legacy | PASS | PASS | PASS |
| --legacy --docker | PASS | PASS | PASS |

All eight requested runs and the extra Compose run reported `SQLite integrity and foreign-key checks passed`. Each populated temporary database returned ok for integrity_check and no rows for foreign_key_check before cleanup. These checks do not prove every application invariant. The demos share one physical host.

## Acceptance criteria

The parent upgrade criterion does not apply because both runtime paths are direct. The new regression test criterion does not apply because the time implementation and dependencies are identical. The audit criterion checks execution, with the warning recorded above.

| # | Criterion | Result |
| --- | --- | --- |
| 1 | Correct repository identified | PASS |
| 2 | Current branch verified | PASS |
| 3 | Baseline commit verified | PASS |
| 4 | Previous hosted CI verified | PASS |
| 5 | Existing changes preserved | PASS |
| 6 | Existing architecture reviewed | PASS |
| 7 | Previous engineering reports reviewed | PASS |
| 8 | Actual source implementation inspected | PASS |
| 9 | Current dependency inventory established | PASS |
| 10 | Chrono version verified | PASS |
| 11 | Direct dependency paths identified | PASS |
| 12 | Transitive dependency paths identified | PASS |
| 13 | Enabled features identified | PASS |
| 14 | Advisory identifier verified | PASS |
| 15 | Advisory classification accurately documented | PASS |
| 16 | Compatible maintained updates evaluated | PASS |
| 17 | Unnecessary dependency features evaluated | PASS |
| 18 | Parent dependency updates evaluated | NOT APPLICABLE |
| 19 | Replacement alternatives evaluated where relevant | PASS |
| 20 | Selected resolution justified | PASS |
| 21 | No unjustified advisory suppression | PASS |
| 22 | No unnecessary dependencies introduced | PASS |
| 23 | Lockfile changes reviewed | PASS |
| 24 | Existing Rust toolchain compatibility preserved | PASS |
| 25 | Existing timestamp formats preserved | PASS |
| 26 | UTC behaviour preserved | PASS |
| 27 | Timestamp precision preserved | PASS |
| 28 | Historical database compatibility preserved | PASS |
| 29 | REST API compatibility preserved | PASS |
| 30 | CLI compatibility preserved | PASS |
| 31 | Recovery scheduling preserved | PASS |
| 32 | Outage grace-period behaviour preserved | PASS |
| 33 | Appropriate regression tests added where necessary | NOT APPLICABLE |
| 34 | Existing storage architecture preserved | PASS |
| 35 | Existing database guarantees preserved | PASS |
| 36 | Existing workflows reviewed | PASS |
| 37 | Supported checkout replacement verified | PASS |
| 38 | Deprecated checkout runtime addressed in workflow configuration | PASS |
| 39 | Existing workflow permissions preserved or justified | PASS |
| 40 | Existing workflow triggers preserved or justified | PASS |
| 41 | Existing verification stages preserved | PASS |
| 42 | Rust formatting passed | PASS |
| 43 | Locked compilation passed | PASS |
| 44 | Strict Clippy passed | PASS |
| 45 | Rust workspace tests passed | PASS |
| 46 | Debug build passed | PASS |
| 47 | Release build passed | PASS |
| 48 | Final dependency audit executed | PASS |
| 49 | Python syntax verification passed | PASS |
| 50 | Python CLI integration tests passed | PASS |
| 51 | Native distributed storage demonstration passed | PASS |
| 52 | Native recovery demonstration passed | PASS |
| 53 | Native CLI demonstration passed | PASS |
| 54 | Docker distributed storage demonstration passed | PASS |
| 55 | Docker recovery demonstration passed | PASS |
| 56 | Docker CLI demonstration passed | PASS |
| 57 | Historical RF1 demonstration passed | PASS |
| 58 | Legacy compatibility demonstration passed | PASS |
| 59 | SQLite integrity checks passed | PASS |
| 60 | SQLite foreign-key checks passed | PASS |
| 61 | Existing Mermaid diagrams verified | PASS |
| 62 | Git diff validation passed | PASS |
| 63 | Affected documentation updated where necessary | PASS |
| 64 | Engineering report completed | PASS |
| 65 | Remaining concerns explicitly documented | PASS |
| 66 | No unrelated architectural changes | PASS |
| 67 | No unrelated product features | PASS |
| 68 | No Phase 8.3 implementation | PASS |
| 69 | No Phase 9 implementation | PASS |
| 70 | Final readiness assessment supported by actual evidence | PASS |

**Totals** 68 PASS, 0 FAIL, 0 BLOCKED, 2 NOT APPLICABLE.

## Readiness

Phase 8.2 is complete locally and ready for review. Phase 8.3 can proceed separately with the Chrono maintenance risk recorded. Verify the updated checkout on GitHub after publication. Local tests and workflow comparison cannot confirm a hosted action run. No Phase 8.3 or Phase 9 work was started.
