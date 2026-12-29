# Phase 9.3 engineering report

**Implementation complete. Physical-machine acceptance pending.**

## Scope and baseline

The goal is one file interface backed by storage contributed by private computers. The checkout started on main at `924559890f8f23afb1db0bb366bfe1bf10995c15`. The [latest baseline run](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52327899811) succeeded for that SHA. Three uncommitted files already contained Firefox request-policy changes, their test and a Zod CSP adjustment. Those changes remain in the working tree. Hosted CI for the combined changes is pending. There was no branch change, commit or push.

The existing coordinator admitted loopback and optionally single-label Docker services. The node allowed loopback or container binding. Existing private TLS, client authentication, enrollment checks, identity files, quota enforcement, placement transactions and recovery were retained. [ADR 0020](../adr/0020-private-lan.md) selects a native Fedora coordinator, local console and explicit private IPv4 storage services. Mixed-host Docker installations would require extra routing and volume management.

## Deployment and authority

Use the [two-computer quick start](../deployment/two-laptops.md) for the exact commands and the [operator guide](../deployment/private-lan.md) for maintenance and physical verification. A hosts a loopback coordinator and one local node. B listens on an assigned private IPv4 address. The coordinator's optional `lan_node_endpoints` lists exact IP and port pairs. Both enrollment and the storage adapter use that policy. LAN nodes enable `private_lan` for their configured address. Wildcard binds, plaintext LAN mode, arbitrary destinations and LAN hostname resolution are outside this path. Network isolation also requires a source-restricted firewall. A local console on A does not require a LAN-facing management interface.

Each operator generates a node key locally. An administrator checks the CSR, signs a matching IP SAN and provisions a separate credential verifier. Only the coordinator receives the outbound bearer and master key. The node holds its UUID in state and storage. Both directories must survive upgrades. A mismatched UUID or conflicting registration requires investigation. Domain labels describe shared hardware as declared by the operator. Neither certificates nor UUIDs prove separate physical machines.

The Fedora user unit uses private permissions, no added privileges, graceful termination and failure restarts. A path-adjusted unit passed systemd verification. The release node passed a transient systemd user service test with equivalent restart, umask, timeout and privilege settings. Readiness over TLS and both identity markers matched before and after a process restart. Enabling at boot and a machine reboot remain untested. A separate rehearsal used the guide's OpenSSL, credential and configuration steps, two temporary native node directories and the release coordinator. It substituted loopback for B, local copies for SSH and foreground processes for installed units. The CLI reported two healthy eligible registrations. No second computer was accessed.

| Environment | Build | Runtime | Networking | Persistence |
| --- | --- | --- | --- | --- |
| Fedora 45 native | PASS | PASS | PASS on loopback | PASS across process restart |
| Other native Linux | NOT TESTED | NOT TESTED | NOT TESTED | NOT TESTED |
| Windows native | BLOCKED | NOT TESTED | NOT TESTED | NOT TESTED |
| Docker Linux | PASS | PASS | PASS on private bridge | PASS across container stop and start |
| Two physical Fedora computers | NOT TESTED | BLOCKED | BLOCKED | BLOCKED |

Only the x86_64 Linux target was installed. Native Windows is unsupported. The protocol uses Unix private-file metadata and flags, capacity uses statvfs, and filesystem publication and directory synchronization require platform-specific validation. No Windows job or installation instructions were added.

## Pool and protection

The coordinator aggregates quota, fresh observations and committed logical bytes in one SQLite statement. It excludes retired nodes from configured contribution. Reachable capacity requires a healthy observation within the freshness window. Eligible capacity also requires active intent, protocol 1 and a positive budget within quota. Managed payload totals cover reachable nodes only. Logical file bytes count each live file independently. Reservations, writing, unsettled and uncertain charges remain separate coordinator counters. The displayed budget already includes reservation effects. Independent summary and replica reads may differ during changes.

The node limits placement by both its configured quota and observed filesystem space after the safety reserve and outstanding writes. Shrinking a quota requires restart and preserves old bytes. Overlapping disks, overhead, stale observations and unequal free space preclude a guaranteed writable estimate. Seven 300 GB contributions give 2.1 TB raw, approximately 1.05 TB at RF2 before overhead. The dashboard uses binary units and computes theoretical remaining bytes from eligible placement space and the default RF. If too few nodes qualify, new unique chunks cannot satisfy that RF.

Upload placement prefers new known domains, then free space and stable identity. Fallback permits distinct nodes sharing one host. No strict physical separation is enforced. The console warns on limited known diversity, reports actual replica evidence, labels stale observations, and retains separate health and intent states. An unavailable owner may return. Loss of the sole coordinator stops management and file access. There are no changes to encryption, payload publication, deduplication, logical deletion or physical retention.

## Integration evidence

The existing Compose helper now accepts `--lan`. CI runs this after the original Compose smoke test. The disposable scenario starts a coordinator and seven storage containers with separate network namespaces, private IP SANs and individual storage mounts on one internal bridge. There is no automatic provisioning for real devices. The pre-existing lab certificate machinery is confined to the demonstration.

- Seven eligible nodes contributed 300 MiB each, giving 2,100 MiB placement space and a theoretical 1,050 MiB at RF2. Two domain labels grouped the seven logical nodes.
- A 256 KiB random upload selected its own owners. In the extended run the durable rows named node4 in group-b and node1 in group-a. Both encrypted generation files were inspected. The logical counter matched the source and payload usage exceeded twice its size. A download matched byte for byte.
- With an owner stopped, six eligible nodes contributed 1,800 MiB. The coordinator reported READABLE_DEGRADED and returned the file. Restart restored eligibility without reenrollment.
- The restart exercise assigned different test quotas drawn from 100, 200, 300 and 500 MiB and reduced one owner to one byte. Its placement space reached zero without erasing the file. A separate spare received a filesystem reserve larger than available space. The test checked exclusion without filling the disk.
- Draining the constrained owner resulted in a completed generation job, at least two verified copies, a valid additional owner outside the original pair and another successful byte comparison. The filesystem-constrained spare received no copy. These are networked process results. Physical repair remains unverified.

## Web and regression evidence

The white console adds a placement bar, quota breakdown, replication estimate, domain warnings and node setup guidance. Node cards and detail show the identity, endpoint, last managed bytes, placement state, reserved charge and observation time. Registration distinguishes invalid settings, conflicts and uncertain outcomes and accepts a credential path only. The topology retains its first-five limit with labels and a link to all nodes. Reviewed real overview, offline, 360px overview, enrollment, card and node-detail captures. Changes included keeping the copy control beside the UUID and refining narrow topology rows.

| Check | Observed result |
| --- | --- |
| Rust | Formatting, locked workspace check, strict all-target Clippy, locked debug and release builds passed. 126 tests passed, zero failed or ignored. |
| Node package | npm ci, format, ESLint, strict type checking and production build passed. Vite emitted existing module directive warnings. 33 unit and component tests passed. |
| Playwright | Chromium 161.0.8219.4 and Edge 159.0.4402.72 each passed 10 of 10 real-cluster scenarios. Stopping node3 reduced reachable quota from 3 GiB to 2 GiB and restart restored it. Four local login screenshot comparisons passed. File layouts covered 1600, 1280, 768 and 360px. |
| Python CLI | 15 passed including private profile and publication behavior. |
| Existing deployments | All nine passed. Default, recovery and CLI each ran natively and with Docker, plus RF1 and both legacy modes. |
| SQLite | Integrity and foreign-key checks passed on each of the nine original demos and the additional LAN demo. |
| Dependencies | npm audit reported zero vulnerabilities. cargo audit scanned 290 dependencies and reported the known unmaintained Chrono 0.4.45 warning RUSTSEC-2026-0543. No dependency or lockfile changes. |
| Documentation | Local Edge rendered 74 of 74 Mermaid diagrams. Five new diagrams cover topology, communication, provisioning, lifecycle, placement, pooling and the seven-laptop example. |

An earlier redundant regression process terminated before completion. Its isolated Compose resources were removed and the full final regression batch completed successfully. The extended LAN scenario was rerun after adding the filesystem-floor and repair assertions. Historical TCP test intermittency and SQLx diagnostic uncertainty remain open. Firefox and WebKit did not receive complete Phase 9.3 runs. The existing browser download cap of 64 MiB, page-local sorting and filtering and activity snapshot limitations remain.

## Release gate and next work

The single Fedora workstation cannot establish physical failure isolation. Complete the [physical acceptance checklist](../deployment/private-lan.md#physical-acceptance) including a real B reboot, network interruption, verified reads and reconnection. Add a third independent machine for physical replacement testing. Preserve evidence separately from private credentials. Confirm hosted CI after publication. The documentation link in the console targets main and becomes available there after publication.

Phase 9.4 can be planned around guided installation, operator approval, pairing expiry, identity verification and recovery from incomplete enrollment. Keep the physical acceptance gate open. Phase 10 retains backup, restoration and credential and certificate lifecycle work. Multi-user administration is separate. Android storage is excluded from the roadmap. No production-readiness claim is made.

## Modified files

- `.github/workflows/ci.yml`
- `README.md`
- `apps/web/e2e/console.spec.ts`
- `apps/web/src/api.test.ts`
- `apps/web/src/api.ts`
- `apps/web/src/app.test.tsx`
- `apps/web/src/components.tsx`
- `apps/web/src/contracts.ts`
- `apps/web/src/nodes.tsx`
- `apps/web/src/shell.tsx`
- `apps/web/src/style.css`
- `crates/meshdrive-coordinator/src/cluster.rs`
- `crates/meshdrive-coordinator/src/config.rs`
- `crates/meshdrive-coordinator/src/metadata.rs`
- `crates/meshdrive-coordinator/src/replication.rs`
- `crates/meshdrive-coordinator/src/services.rs`
- `crates/meshdrive-coordinator/src/startup.rs`
- `crates/meshdrive-node/src/config.rs`
- `crates/meshdrive-node/src/main.rs`
- `crates/meshdrive-node/src/startup.rs`
- `crates/meshdrive-protocol/src/node.rs`
- `deploy/demo.py`
- `docs/api/browser.md`
- `docs/deployment/deployment-model.md`
- `docs/index.md`
- `docs/roadmap.md`
- `docs/security/secure-cluster.md`
- `apps/web/src/pool.tsx`
- `deploy/meshdrive-node.service`
- `docs/adr/0020-private-lan.md`
- `docs/deployment/private-lan.md`
- `docs/deployment/two-laptops.md`
- `docs/phases/phase-09.3-report.md`

## Individual acceptance criteria

129 PASS, 11 BLOCKED, 0 FAIL, 0 NOT APPLICABLE. The eleven physical criteria require two computers. Other network results refer to real requests between isolated services on one bridge. Placement, repair and registration results cover the software path only. No test on one host establishes physical independence.

| # | Criterion | Status | Evidence or blocker |
| --- | --- | --- | --- |
| 1 | Correct repository and baseline verified. | PASS | Git main and full baseline SHA above |
| 2 | Existing hosted CI status verified. | PASS | Hosted run 52327899811 concluded successfully |
| 3 | Existing deployment architecture inspected. | PASS | Configuration, endpoint policy, service handlers and Compose reviewed |
| 4 | Private LAN architecture documented. | PASS | Private LAN guide and two-computer diagram |
| 5 | Architecture decision record created. | PASS | ADR 0020 |
| 6 | Existing loopback mode preserved. | PASS | Native default, recovery and CLI demonstrations |
| 7 | Existing Docker mode preserved. | PASS | Original Compose demonstrations |
| 8 | Explicit LAN deployment configuration implemented. | PASS | Exact coordinator endpoints and opt-in node listener exercised by --lan |
| 9 | Existing TLS guarantees preserved. | PASS | Existing CA, IP SAN and TLS transport used in LAN demonstration |
| 10 | Existing credential separation preserved. | PASS | Manual verifier procedure and lab mount separation |
| 11 | Existing coordinator authority preserved. | PASS | Registration, placement and repair remain coordinator handlers |
| 12 | Existing protocol compatibility preserved. | PASS | Existing CLI, SDK and protocol tests plus additive summary fields |
| 13 | No unrestricted endpoint configuration introduced. | PASS | Exact socket tests reject unmatched addresses and ports |
| 14 | No unnecessary cryptographic changes. | PASS | No crypto implementation changed |
| 15 | No distributed consensus introduced. | PASS | Single coordinator retained |
| 16 | Persistent node identity supported. | PASS | Matching UUID markers before and after restart |
| 17 | Configurable storage directory supported. | PASS | Native rehearsal used dedicated state and storage paths |
| 18 | Configurable contribution quota supported. | PASS | LAN test changed quota on restart |
| 19 | Actual filesystem availability considered. | PASS | Filesystem safety floor excluded the spare |
| 20 | Existing capacity reservations preserved. | PASS | Reservation debit and stale sample regression |
| 21 | Quota limitations documented. | PASS | Operator guide capacity section |
| 22 | Persistent node state preserved. | PASS | User service restart and container restart |
| 23 | Linux deployment documented. | PASS | Fedora quick start |
| 24 | Linux service operation verified. | PASS | Transient user service, two HTTPS readiness checks and matching identities |
| 25 | Windows compatibility evaluated. | PASS | Unix TLS and filesystem assumptions reviewed |
| 26 | Windows support claims evidence-based. | PASS | Windows marked unsupported without a runtime claim |
| 27 | Manual provisioning documented. | PASS | CSR, trust, UUID and credential steps rehearsed locally |
| 28 | Physical-node registration supported. | PASS | Same enrollment path exercised with private IP SANs on isolated endpoints |
| 29 | Duplicate identity handling preserved. | PASS | Existing duplicate rejection and CLI registration tests |
| 30 | Restart behaviour verified. | PASS | Service restart and original node ID returned |
| 31 | Aggregate configured capacity accurate. | PASS | Seven quotas summed to 2100 MiB |
| 32 | Reachable capacity accurate. | PASS | Six reachable nodes summed to 1800 MiB during outage |
| 33 | Eligible capacity accurate. | PASS | Constrained nodes excluded after restart |
| 34 | Stored physical bytes accurately represented. | PASS | Managed payload counter compared with encrypted payload sizes |
| 35 | Reservations accurately represented. | PASS | Coordinator RESERVED state aggregate and existing reservation tests |
| 36 | Available placement capacity accurately represented. | PASS | Seven-node available budget and charged fixture |
| 37 | Logical storage usage accurately represented where supported. | PASS | Logical counter matched the 256 KiB upload |
| 38 | Replication overhead explained. | PASS | Operator guide distinguishes overhead and shared generations |
| 39 | Theoretical usable capacity labelled correctly. | PASS | Dashboard RF2 estimate and component test |
| 40 | Unequal node capacities supported. | PASS | Mixed quotas and one-byte limit |
| 41 | Offline capacity excluded from eligible capacity. | PASS | Stopped owner excluded in LAN and browser tests |
| 42 | Stale observations clearly identified. | PASS | Stale timestamp Rust test and UI fixture |
| 43 | Storage units consistent. | PASS | Binary formatting tests and decimal guide example |
| 44 | No fabricated capacity values. | PASS | Unknown node capacity and invalid pool fixtures |
| 45 | Existing deduplication semantics preserved. | PASS | Existing concurrent dedup and generation reuse checks |
| 46 | Existing failure-domain semantics inspected. | PASS | Placement candidate ordering inspected |
| 47 | Physical failure domains documented. | PASS | Guide explains operator labels and shared hardware |
| 48 | Logical nodes distinguished from physical machines. | PASS | Seven logical services explicitly distinguished from computers |
| 49 | Shared-host replicas represented accurately. | PASS | One-domain browser lab displayed a warning |
| 50 | Placement policy documented. | PASS | ADR and operator guide describe preference and fallback |
| 51 | Insufficient physical diversity communicated. | PASS | Browser assertion on limited domain diversity |
| 52 | No unsupported hardware fault-tolerance claims. | PASS | Conditional availability statements in guide and UI |
| 53 | Actual replica ownership verified. | PASS | Two durable owners and corresponding payloads inspected |
| 54 | Existing white theme preserved. | PASS | White background assertions and browser review |
| 55 | Existing pixel-inspired design preserved. | PASS | Topology, icons and responsive captures |
| 56 | Node setup guidance implemented. | PASS | Setup component tests and enrollment dialog |
| 57 | Physical-node registration workflow functional. | PASS | Provisioned service registered through UI and private IP registration via same handler |
| 58 | Node capacity details accurate. | PASS | Node detail assertions and reviewed cards |
| 59 | Storage-pool dashboard implemented. | PASS | Overview capacity assertions and live quota transition |
| 60 | Replication-aware capacity information displayed. | PASS | RF2 estimate checked in browser and unit test |
| 61 | Physical topology information accurate. | PASS | Returned nodes with actual intent, health and declared domain |
| 62 | Offline node states displayed. | PASS | Offline fixture and interrupted live node |
| 63 | Stale observations displayed. | PASS | Stale placement display tested with fixture |
| 64 | Connectivity errors understandable. | PASS | Registration status mapping tests and service guidance |
| 65 | Existing file workflows preserved. | PASS | Real upload, verification, download, rename and logical delete |
| 66 | Existing repair workflows preserved. | PASS | Evaluation, job details, drain and retirement browser scenarios |
| 67 | Existing session management preserved. | PASS | Session restoration, restart, expiry and logout |
| 68 | No node secrets exposed in the browser. | PASS | Registration inputs inspected and tested with reference only |
| 69 | Responsive layouts verified. | PASS | Responsive checks at four widths plus mobile pool |
| 70 | Real screenshots inspected. | PASS | Real pool, interruption, setup and node screenshots inspected |
| 71 | Multi-host integration scenario implemented. | PASS | Private-IP scenario with separate container network namespaces |
| 72 | Cross-network upload verified. | PASS | Upload across coordinator and private node interfaces on one bridge |
| 73 | Cross-network download verified. | PASS | Byte-matched download across those interfaces |
| 74 | Actual replica ownership inspected. | PASS | Durable rows and both .mchk files |
| 75 | Node interruption behaviour verified. | PASS | Observed READABLE_DEGRADED and continued download |
| 76 | Node reconnection behaviour verified. | PASS | Seven nodes returned to eligibility |
| 77 | Persistent identity after restart verified. | PASS | Same owner and matching local UUID files after restart |
| 78 | Capacity exhaustion behaviour verified. | PASS | One-byte quota and filesystem floor |
| 79 | Heterogeneous capacity scenario verified. | PASS | Exact updated aggregate compared with mixed quotas |
| 80 | Seven-node integration scenario verified. | PASS | Seven registered and eligible logical nodes |
| 81 | Failure-domain scenario verified. | PASS | Two groups and actual placement in both |
| 82 | Repair behaviour verified. | PASS | Completed repair job, verified counts and replacement receipt |
| 83 | Existing metadata durability preserved. | PASS | Restart tests and SQLite checks |
| 84 | Existing encryption guarantees preserved. | PASS | Protected payload and corruption tests |
| 85 | Existing storage formats preserved. | PASS | Legacy and secure format suites |
| 86 | Existing logical deletion semantics preserved. | PASS | CLI and browser logical delete cases |
| 87 | No physical garbage collection introduced. | PASS | No collection operation added |
| 88 | Two independent physical computers available. | BLOCKED | Only one physical host accessible |
| 89 | Coordinator running on reference machine. | BLOCKED | No coordinator participating in a two-computer reference run |
| 90 | Second physical storage node running. | BLOCKED | No second physical host available |
| 91 | Both nodes registered and eligible. | BLOCKED | Two native processes do not establish two physical participants |
| 92 | Separate physical failure domains established. | BLOCKED | No independent failure boundaries available |
| 93 | Test file stored across physical machines. | BLOCKED | No cross-computer write performed |
| 94 | Download integrity verified. | BLOCKED | Only automated network and local download results available |
| 95 | Physical node restart verified. | BLOCKED | No second-machine restart or reboot |
| 96 | Physical node disconnection verified. | BLOCKED | Container stop cannot establish a physical disconnection |
| 97 | Physical node reconnection verified. | BLOCKED | No second-machine network restoration |
| 98 | Actual physical deployment evidence recorded. | BLOCKED | No qualifying hardware run to record |
| 99 | Rust formatting passed. | PASS | cargo fmt --all -- --check |
| 100 | Locked workspace compilation passed. | PASS | cargo check --workspace --locked |
| 101 | Strict Clippy passed. | PASS | Locked all-target Clippy with warnings denied |
| 102 | Rust tests passed. | PASS | 126 passed |
| 103 | Debug build passed. | PASS | Locked debug build |
| 104 | Release build passed. | PASS | Locked release build |
| 105 | Rust dependency review completed. | PASS | cargo audit with documented Chrono warning |
| 106 | Frontend formatting passed. | PASS | npm run format |
| 107 | Frontend linting passed. | PASS | npm run lint |
| 108 | Type checking passed. | PASS | npm run typecheck |
| 109 | Frontend tests passed. | PASS | 33 passed |
| 110 | Frontend production build passed. | PASS | Vite production build |
| 111 | Browser integration tests passed. | PASS | 10 Chromium and 10 Edge scenarios |
| 112 | Frontend dependency review completed. | PASS | npm audit and unchanged lockfile |
| 113 | Python CLI tests passed. | PASS | 15 Python CLI tests |
| 114 | Nine existing deployment demonstrations passed. | PASS | Nine original demonstrations and one additional LAN scenario |
| 115 | SQLite integrity checks passed. | PASS | All ten integrity checks |
| 116 | SQLite foreign-key checks passed. | PASS | All ten foreign-key checks |
| 117 | Existing CLI compatibility preserved. | PASS | Existing CLI demonstrations and native guide rehearsal |
| 118 | Existing SDK compatibility preserved. | PASS | Workspace client tests and existing SDK consumers |
| 119 | Git diff validation passed. | PASS | Working tree diff and new-file whitespace checks |
| 120 | CI verification updated where required. | PASS | Existing workflow extended with --lan |
| 121 | Multi-host deployment guide completed. | PASS | Private LAN operator guide |
| 122 | Linux quick start completed. | PASS | Two-laptop quick start |
| 123 | Windows support status documented. | PASS | Platform matrix and portability notes |
| 124 | Node provisioning documented. | PASS | Manual CSR and credential procedure |
| 125 | Storage allocation documented. | PASS | Quota and storage root examples |
| 126 | Network requirements documented. | PASS | Source-restricted firewall, addressing and diagnostics |
| 127 | TLS requirements documented. | PASS | CA verification, IP SANs and renewal guidance |
| 128 | Physical failure-domain behaviour documented. | PASS | Shared-host and placement policy sections |
| 129 | Seven-laptop example documented. | PASS | Decimal seven-laptop illustration |
| 130 | Coordinator availability limitations documented. | PASS | Coordinator failure limits in guide |
| 131 | Mermaid diagrams verified. | PASS | 74 of 74 local renders |
| 132 | README updated. | PASS | Root deployment overview and links |
| 133 | Roadmap updated. | PASS | Milestones updated without Android |
| 134 | Engineering report completed. | PASS | This report and assessment |
| 135 | Outstanding limitations documented. | PASS | Platform and operational limits above |
| 136 | Phase 9.4 requirements identified. | PASS | Pairing scope and verification gates above |
| 137 | No unauthorized scope expansion. | PASS | Changes limited to deployment, pooling, tests and documentation |
| 138 | No unsupported production-readiness claims. | PASS | Physical release gate remains open |
| 139 | No unauthorized commit. | PASS | HEAD remained at baseline |
| 140 | No unauthorized push. | PASS | No push performed |
