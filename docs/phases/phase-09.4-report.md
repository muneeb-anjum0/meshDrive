# Phase 9.4 • Guided installation and device onboarding

**Phase 9.4 implementation complete. Physical-machine acceptance pending.**

## Objective and baseline

Make a new private pool usable without asking a beginner to write daemon configuration, hand-author certificate extensions or move private keys. Use the [installation guide](../deployment/install.md) and [two-computer quick start](../deployment/onboarding.md) from a checkout that contains these changes.

Started with clean main at `026a6e4f4c12275f1ff935e359a746a3027b6ee0`. The [hosted Phase 9.3 workflow](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52500440461) succeeded on that commit. Inspected the existing seven-crate workspace, daemon configuration and identity handling, enrollment and browser sessions, placement, storage safety, recovery, CLI, deployment examples, service definition, console, CI and engineering documentation. The old path required manual TLS, UUID, bearer and verifier handling, paths, configuration, startup and registration. It remains available for custom deployments.

## Architecture and authority

[ADR 0021](../adr/0021-device-onboarding.md) compares manual provisioning, guided local setup and introducing enrollment infrastructure. The local helper automates repetitive work with Python, OpenSSL and existing binaries. A remote service would require another trust bootstrap and network lifecycle. This design adds no listener or discovery.

| Boundary | Responsibility |
| --- | --- |
| Coordinator computer | Sole metadata authority. Retains SQLite, master key, admin token, per-node outbound credentials and exact approved addresses. The management origin is https://127.0.0.1:9443. |
| Storage computer | Creates its own key and UUID, selects the disk and quota, holds a verifier and serves the existing encrypted storage protocol. The operator restricts TCP 9444 to A. |
| Human operators | Authenticate one another and transport files confidentially. Compare fingerprints independently. A checks the device and types the exact address before issuing a certificate. Protect the signing key separately between uses. |
| Browser | The existing authenticated administrator reviews public proposed fields, confirms the operator check and submits the existing registration request. The coordinator verifies the live identity and returns its observation. Signing alone grants no pool membership. Existing CLI enrollment remains available. |

This is an operational trust model. An operator must independently verify addresses and labels. A fingerprint cannot authenticate an unknown operator. An administrator with the existing CLI can register a manually provisioned device without using the wizard. No change to credentials on the wire, SQL schema, encrypted payload format, RF, reservations, SDK, browser session rules or repair policy.

## Installation, allocation and recovery

- **Coordinator.** The locked source build installs the daemon, CLI, compiled web assets and user unit. Init stages RF2, local TLS, operator CA and private configuration. Startup creates metadata and the admin token. A second init preserves the key. A new private socket requires restarting the coordinator and signing back in.
- **Node.** Install builds the node only. Request collects the display name, domain, IPv4, positive whole decimal GB and a dedicated path. Private ownership, empty directory, hard links, available space and identity markers are checked. A request over available space warns explicitly. No allocation occurs in advance. Actual writes obey quota and the node's 64 MiB safety reserve.
- **Lifecycle.** A signing request lasts 24 hours before approval. Reject records a decision against those exact bytes. Refresh preserves the key and UUID. The approved review and response are persistent. Finish checks the response fingerprint, UUID, certificate chain, server purpose, IP and key match. Local files use private permissions, serialization with a lock and staged publication. Repeat the same step after interruption. Retain original state. This is not a transaction across computers.
- **Cancellation.** A dismissed browser draft has no authority. After an uncertain outcome check the durable list before retry. Rejecting a pending file cannot revoke a certificate or undo registration. Issued but unused credentials, responses and allowlist entries require operator review. The local node cannot observe a remote rejection.
- **Services.** Start reloads and enables the systemd user unit. Preflight requires the configured volume and original contribution marker. Failure retries after 15 seconds. A status check shows local service and TLS readiness, identity, configured quota, scanned payload bytes, free space and estimated headroom before reservations. Local readiness cannot establish eligibility. Updates stage a build and switch a link. Uninstall leaves identity, state, previous builds and storage. There is no automatic migration of manual installations.

## Console, visual design and accessibility

An empty authenticated overview describes the coordinator and offers **Add storage node**. The white console retains its pixel-inspired disk icon. The dialog separates preparation, public JSON or manual entry, and explicit approval. The requested contribution is informational and omitted from the enrollment POST. Confirmation displays the returned name, UUID, quota, health, placement at registration and links to details and the pool. Refresh for subsequent changes.

Reviewed real Chromium captures of the empty overview, setup, approval, registration, populated pool, offline state and narrow setup, approval and pool. Tightened setup spacing after inspecting the first captures. On small screens the dialog scrolls vertically. Browser checks covered named modal dialogs, Escape, keyboard checkbox activation, focus, narrow widths, reduced motion, a delayed real submission and invalid input. This does not establish full screen-reader or WCAG conformance. The web link to the new guide requires publication to main. The same document is available locally.

## Verification and evidence

| Environment | What ran | Limits |
| --- | --- | --- |
| Fedora 45 native | Locked debug and release builds, fresh disposable installations, real coordinator and node processes, loopback TLS, persistent IDs and restarts. Both user unit definitions passed systemd-analyze verification and real start and restart with successful TLS readiness. | Temporary runtime unit names and disposable home paths replaced the real account paths for this check. Links were removed. Login, lingering, reboot and a real second computer remain unverified. |
| Other native Linux | No separate distribution tested locally. | Hosted job pending. No native support claim. |
| Linux Docker | Existing Compose deployments, persistent data on process restart, seven private endpoints and browser tests on one machine. | Containers use lab provisioning and process supervision. No guided systemd installation in Docker. |
| Native Windows | No build, install, service, runtime, persistence or network verification. | Unsupported. |

### Seven-node and capacity evidence

`python3 deploy/test_setup.py -v` uses temporary home directories and real release binaries. Service commands are stubbed in this suite to avoid changing account settings. Fedora service execution was checked separately. The suite covers missing prerequisites, permission and identity conflicts, quota rejection, cancellation, expiry, wrong fingerprints, repeated authorization, interrupted finish, update, missing mount, duplicate registration, status and preserved state after removal. A second case generates a private address configuration, verifies exact allowlisting once after repeated approval, verifies the response and starts the loopback coordinator. It does not bind the test private IP on a second machine.

Seven logical native nodes each contributed 1 GB. Membership stayed unchanged until each authenticated CLI registration. The snapshot reported seven eligible nodes and 7,000,000,000 configured bytes. A random 100,000-byte upload produced two durable owners. A byte-digest comparison passed with one owner stopped. Node restart retained identity, coordinator restart retained seven registrations and drain reached safe retirement with at least two other valid observations. The separate LAN lab observed 2,100 MiB raw, 1,050 MiB theoretical RF2, encrypted owners in two labelled groups, degraded reads, heterogeneous quotas, exhaustion, restart, filesystem floor and repair. All labels in these labs are logical.

The console test went from zero to three devices and checked 3 GiB and 1.5 GiB theoretical, limited domain diversity and lost reachability. Placement depends on current health, administrative state, reservations, physical disk headroom and sufficient distinct nodes. Seven 300 GB machines would offer 2.1 TB raw and approximately 1.05 TB theoretical RF2 before overhead. No such disk allocation or physical independence was claimed.

### Regression results

| Check | Local outcome |
| --- | --- |
| Rust | cargo fmt --all -- --check, locked workspace check, strict all-target Clippy with warnings denied, debug and release builds passed. Locked workspace tests passed 126 with zero failed or ignored. |
| Web | npm ci, format, lint, typecheck, 34 Vitest unit/component tests, production build and four login visual checks passed. Bundler issued module-level use client directive warnings. |
| Playwright | Chromium 161.0.8219.4 and Edge 159.0.4402.72 each passed 10 real HTTPS scenarios, including three registrations, file management, session interruption, drain and retirement. Disposable Chromium labs use the existing leaf-key pin. |
| Firefox | Firefox 162.0.1 smoke test using a temporary NSS profile with the generated CA, native coordinator and node, sign-in and registration from the actual helper output. No full Firefox suite. WebKit runtime unavailable. |
| Deployment | 15 Python CLI tests and two guided setup tests passed. Ten demo modes passed, covering default, recovery, CLI, Docker, Docker recovery, Docker CLI, RF1, legacy, legacy Docker and LAN. Legacy modes remain test-only. |
| SQLite | Integrity returned ok and foreign-key checks returned no violations across all ten demos and the native seven-node scenario. |
| Dependencies | No new package or lockfile changes. npm audit reported zero vulnerabilities. cargo audit scanned 290 dependencies and reported the known [Chrono 0.4.45 maintenance warning](https://rustsec.org/advisories/RUSTSEC-2026-0543) with no fixed upgrade. |
| CI and documentation | Preserved existing checks and added disposable guided tests to CI. Hosted verification of this working tree is pending. Updated installation, quick start, manual UI steps, seven-host guidance, design, ADR, index, README and roadmap. Rendered 78 of 78 Mermaid diagrams, including four new diagrams. Git diff whitespace validation passed. |

## Remaining limits and Phase 10 readiness

Only one physical workstation was available. Follow the [physical checklist](../deployment/private-lan.md#physical-acceptance) to establish real ownership, verified reads, loss, reconnection and reboot. Require a third independent destination for physical replacement testing. A private address configuration and a bridge test cannot substitute for this evidence.

The setup assumes a trusted service account, standard home layout, stable addresses and local storage. A hot-unplugged disk, unattended boot and power loss were not tested. The CA key is initially on A under account permissions. Operators handle offline custody, transport, firewall, backups and renewal before 90-day leaf and 365-day CA expiry. There is no automatic revocation, discovery, coordinator failover or release installer. Physical acceptance and hosted verification remain open before the next phase. No production readiness claim. Phase 10 was not started.

## Modified file inventory

- Updated `.github/workflows/ci.yml`
- Updated `README.md`
- Updated `apps/web/e2e/console.spec.ts`
- Updated `apps/web/src/app.test.tsx`
- Updated `apps/web/src/nodes.tsx`
- Updated `apps/web/src/shell.tsx`
- Updated `apps/web/src/style.css`
- Updated `deploy/demo.py`
- Updated `docs/deployment/private-lan.md`
- Updated `docs/deployment/two-laptops.md`
- Updated `docs/index.md`
- Updated `docs/interfaces/web-ui-design.md`
- Updated `docs/roadmap.md`
- Added `apps/web/src/onboarding.tsx`
- Added `deploy/guided-meshdrive-coordinator.service`
- Added `deploy/guided-meshdrive-node.service`
- Added `deploy/setup.py`
- Added `deploy/test_setup.py`
- Added `docs/adr/0021-device-onboarding.md`
- Added `docs/deployment/install.md`
- Added `docs/deployment/onboarding.md`
- Added `docs/phases/phase-09.4-report.md`

## Individual acceptance decisions

140 PASS, 10 BLOCKED, 0 FAIL, 0 NOT APPLICABLE. The physical section requires independent computers. Other results refer to the environments listed above.

| ID | Requirement | Result | Evidence or constraint |
| --- | --- | --- | --- |
| 1 | Baseline commit verified. | PASS | main HEAD matched the full expected SHA. |
| 2 | Hosted CI baseline verified. | PASS | Actions run 52500440461 succeeded for that SHA. |
| 3 | Existing architecture inspected. | PASS | Reviewed the existing deployment, storage, session and enrollment paths. |
| 4 | Onboarding architecture evaluated. | PASS | ADR 0021 weighs command-only, helper and service options. |
| 5 | ADR created. | PASS | docs/adr/0021-device-onboarding.md records the decision. |
| 6 | Existing coordinator authority preserved. | PASS | Registration still commits at the single coordinator. |
| 7 | Existing node identity preserved. | PASS | Setup integration matched the stored UUID after restart. |
| 8 | Existing private LAN restrictions preserved. | PASS | Private endpoint test checked exact allowlisting and loopback management. |
| 9 | Existing manual provisioning preserved. | PASS | Manual entry registered the second browser lab node. |
| 10 | Existing storage architecture preserved. | PASS | Existing Rust and storage formats unchanged, RF2 round trip passed. |
| 11 | Existing browser authentication preserved. | PASS | Session, origin and expiry regressions passed. |
| 12 | No unnecessary new service architecture. | PASS | Local helper and two existing daemon roles only. |
| 13 | Trust boundaries documented. | PASS | ADR and authority table specify signing, transport and ownership. |
| 14 | Unsupported platform claims avoided. | PASS | Platform table separates Fedora from unverified systems. |
| 15 | Physical acceptance gate preserved. | PASS | Physical checklist remains an independent gate. |
| 16 | Coordinator installation simplified. | PASS | Coordinator install builds CLI, assets and service together. |
| 17 | Node installation simplified. | PASS | Node installation stages a locked build and user unit. |
| 18 | Prerequisites validated. | PASS | Missing tool test, OpenSSL and Node version checks and pinned Rust build. |
| 19 | Existing installation detected. | PASS | Repeated node install returned existing installation guidance. |
| 20 | Existing state preserved. | PASS | Coordinator restart retained the seven registrations. |
| 21 | Existing keys preserved. | PASS | Repeated init and update retained original key fingerprints. |
| 22 | Existing identity preserved. | PASS | Repeat request and daemon restart kept the identity marker. |
| 23 | Installation errors actionable. | PASS | Missing program, conflicting volume and reservation errors identify the problem. |
| 24 | Persistent configuration generated correctly. | PASS | Native daemons loaded generated TOML. LAN configuration checked separately. |
| 25 | Service installation supported. | PASS | Disposable homes received user units for both roles. |
| 26 | Ordinary service execution unprivileged. | PASS | Both units ran under an ordinary Fedora user manager. |
| 27 | Repeat installation handled safely. | PASS | Reinstall returned without changing the managed release. |
| 28 | Compatible updates documented. | PASS | Install guide describes compatible update and restart. Node replacement tested. |
| 29 | Non-destructive uninstall documented. | PASS | Uninstall kept the selected directory, marker and node key. |
| 30 | Fedora installation verified. | PASS | Fedora 45 source installations in temporary homes succeeded. |
| 31 | Guided setup implemented. | PASS | Interactive request and confirmation ran for seven identities. |
| 32 | Device name configurable. | PASS | Distinct desk names entered during guided setup. |
| 33 | Storage directory configurable. | PASS | Separate private disk directory per node. |
| 34 | Storage quota configurable. | PASS | Positive decimal GB accepted and zero rejected. |
| 35 | Failure domain configurable. | PASS | Domain prompt and labels carried through registration. |
| 36 | Directory permissions validated. | PASS | Overly open mode refused. Private directory and link probe succeeded. |
| 37 | Filesystem availability considered. | PASS | Free space and 64 MiB floor checked. Missing mount refused. |
| 38 | Existing storage markers preserved. | PASS | Existing marker survived attempted adoption unchanged. |
| 39 | Configuration validation implemented. | PASS | Field checks, TOML parsing, preflight and daemon startup exercised. |
| 40 | Repeated setup handled. | PASS | Request, authorization and finish repeated without changing the key. |
| 41 | Interrupted setup recoverable. | PASS | Partial certificate state resumed before configuration publication. |
| 42 | Local status available. | PASS | TLS readiness and managed byte scan matched native disk contents. |
| 43 | Persistent identity verified. | PASS | Identity verified on disk before and after process restart. |
| 44 | Service startup verified. | PASS | Temporary Fedora systemd units started and restarted both roles. |
| 45 | Unsupported configurations explained. | PASS | Guide covers address, port, platform and storage restrictions. |
| 46 | Administrator onboarding workflow implemented. | PASS | Local signing plus authenticated console registration exercised in Firefox. |
| 47 | Node operator workflow implemented. | PASS | Request, private reply verification and node activation ran end to end. |
| 48 | Device approval required. | PASS | Wrong IP declined. Explicit confirmation precedes browser POST. |
| 49 | Identity verification preserved. | PASS | TLS IP and key check plus live coordinator UUID check retained. |
| 50 | Credential separation preserved. | PASS | Admin token, outbound credential and verifier remain distinct. |
| 51 | TLS verification preserved. | PASS | Native readiness verified the CA. Firefox used an isolated trust database. |
| 52 | Temporary onboarding state handled where applicable. | PASS | Private review records persist and draft dialog data is transient. |
| 53 | Cancellation handled. | PASS | Local cancellation, rejected file and Escape dismissal tested. |
| 54 | Expiration handled where applicable. | PASS | Outdated signing request rejected and refresh exercised. |
| 55 | Duplicate registration prevented. | PASS | Duplicate CLI submission rejected for each native node. |
| 56 | Incomplete onboarding recoverable. | PASS | Same inputs resumed partial finish and repeated authorization. |
| 57 | Existing registered devices preserved. | PASS | Node count remained correct as each additional registration was approved. |
| 58 | Coordinator-confirmed completion required. | PASS | UI waits for successful POST with matching node ID. |
| 59 | Registration distinguished from eligibility. | PASS | Success panel reports health and placement independently. |
| 60 | No unauthorized enrollment. | PASS | No new enrollment route. Auth and origin tests passed and unsigned membership stayed unchanged. |
| 61 | No unnecessary credential exposure. | PASS | Public schema rejects extra fields. Private keys excluded from transfer files. |
| 62 | No broad network access introduced. | PASS | No automated firewall changes. LAN test kept the management bind local. |
| 63 | No unsupported automatic discovery. | PASS | Address input required. No discovery process added. |
| 64 | Manual fallback functional. | PASS | Existing manual fields registered a Compose service. |
| 65 | Multiple-device onboarding verified. | PASS | Seven native CLI and three browser registrations in separate environments. |
| 66 | White theme preserved. | PASS | White theme browser assertions and image review. |
| 67 | Pixel-inspired design preserved. | PASS | Existing disk icon and console styles retained. |
| 68 | First-run experience improved. | PASS | Empty cluster welcome and zero registration assertions. |
| 69 | Add device workflow implemented. | PASS | Browser traversed preparation, details and approval. |
| 70 | Installation guidance accurate. | PASS | Displayed install, request and restart commands match the helper. |
| 71 | Supported operating systems labelled. | PASS | Dialog explicitly identifies Fedora and unsupported Windows. |
| 72 | Proposed device information displayed. | PASS | Approval capture shows identity, contribution, address and domain. |
| 73 | Approval interface functional. | PASS | Keyboard confirmation and authenticated enrollment succeeded. |
| 74 | Loading states accurate. | PASS | Delayed real POST showed disabled Submitting control. |
| 75 | Failure states actionable. | PASS | Invalid fields, duplicate backend rejection and interruption handling tested. |
| 76 | Successful registration displayed. | PASS | Matching registered name and confirmed quota asserted. |
| 77 | Pending devices excluded from available capacity. | PASS | Native membership count checked before each registration. No draft enters pool data. |
| 78 | Responsive layout verified. | PASS | Narrow dialog and pool captures checked for horizontal overflow. |
| 79 | Keyboard navigation verified. | PASS | Escape, Space and focus assertions exercised. |
| 80 | Reduced motion preserved. | PASS | Reduced-motion browser coverage retained and enabled during onboarding. |
| 81 | Accessible dialogs verified. | PASS | Named native dialogs, labelled controls and keyboard checks. No full accessibility audit. |
| 82 | Real screenshots inspected. | PASS | Real captures reviewed as recorded in the visual section. |
| 83 | No fictional metrics. | PASS | Dashboard observations from actual coordinator responses. |
| 84 | No nonexistent download links. | PASS | Only source instructions and documentation links provided. |
| 85 | Existing management pages preserved. | PASS | Explorer, recovery, nodes, activity and settings browser coverage passed. |
| 86 | Newly enrolled nodes appear in the pool. | PASS | Immediate listing and subsequent overview checked after enrollment. |
| 87 | Configured capacity accurate. | PASS | Native total matched seven billion configured bytes. |
| 88 | Reachable capacity accurate. | PASS | Compose stop and refresh showed loss of reachable capacity. |
| 89 | Eligible capacity accurate. | PASS | Seven eligible native devices and outage/exhaustion checks. |
| 90 | Replication overhead explained. | PASS | Console and guide distinguish RF2 upper bound from raw contribution. |
| 91 | Existing placement behaviour preserved. | PASS | RF2 durable owners and existing placement regressions passed. |
| 92 | Physical failure domains represented accurately. | PASS | Domain labels shown as operator input. Shared host warning tested. |
| 93 | Seven-node onboarding scenario verified. | PASS | Fresh coordinator and seven independent logical node states. |
| 94 | Existing upload workflow preserved. | PASS | Native and console uploads succeeded. |
| 95 | Existing download workflow preserved. | PASS | Digest matched with one owner stopped. Browser integrity flow passed. |
| 96 | Existing repair workflow preserved. | PASS | Drain produced two other valid observations. LAN repair confirmed. |
| 97 | Existing drain workflow preserved. | PASS | Drain reached safe retirement in native integration. |
| 98 | Existing retirement workflow preserved. | PASS | Browser confirmation and retirement scenario passed. |
| 99 | Existing CLI compatibility preserved. | PASS | Fifteen Python CLI tests plus CLI deployment runs passed. |
| 100 | Existing SDK compatibility preserved. | PASS | SDK unchanged. Workspace builds, tests and SDK-backed CLI round trips passed. |
| 101 | Second independent physical computer available. | BLOCKED | Only one independent workstation available. |
| 102 | Node installed on second computer. | BLOCKED | No second host for native installation. |
| 103 | Actual LAN communication verified. | BLOCKED | Private Docker bridge only. No two-host LAN. |
| 104 | Physical device onboarding verified. | BLOCKED | Guided enrollment used local processes. |
| 105 | Coordinator registration verified. | BLOCKED | No physical remote registration could be observed. |
| 106 | Cross-machine replica ownership verified. | BLOCKED | Distinct logical owners cannot establish separate hardware. |
| 107 | File integrity verified. | BLOCKED | Cross-machine byte comparison awaits physical placement. |
| 108 | Physical network interruption verified. | BLOCKED | Service stop on one host cannot demonstrate a physical link outage. |
| 109 | Reconnection verified. | BLOCKED | Independent laptop reconnection unavailable. |
| 110 | Computer restart verified. | BLOCKED | No independent computer reboot. User service restart tested separately. |
| 111 | Rust formatting passed. | PASS | Workspace rustfmt check exited zero. |
| 112 | Locked compilation passed. | PASS | Locked workspace check exited zero. |
| 113 | Strict Clippy passed. | PASS | All-target Clippy with warnings denied exited zero. |
| 114 | Rust tests passed. | PASS | 126 Rust tests passed with none ignored. |
| 115 | Debug build passed. | PASS | Locked workspace debug build succeeded. |
| 116 | Release build passed. | PASS | Locked workspace release build succeeded. |
| 117 | Rust dependency review completed. | PASS | RustSec review retained the documented Chrono advisory. |
| 118 | Frontend formatting passed. | PASS | npm run format passed. |
| 119 | Frontend linting passed. | PASS | npm run lint passed. |
| 120 | Strict TypeScript passed. | PASS | npm run typecheck passed. |
| 121 | Frontend tests passed. | PASS | 34 Vitest tests passed across four files. |
| 122 | Production frontend build passed. | PASS | Vite production bundle built successfully with directive warnings. |
| 123 | Browser integration passed. | PASS | Ten scenarios each on Chromium and Edge. Separate Firefox smoke. |
| 124 | Frontend dependency review completed. | PASS | npm audit reported zero known vulnerabilities. |
| 125 | Python CLI tests passed. | PASS | deploy/test_cli.py passed 15 tests. |
| 126 | Ten established deployment scenarios passed. | PASS | Ten demo variants listed in regression results exited zero. |
| 127 | SQLite integrity checks passed. | PASS | All ten demo databases and seven-node database returned ok. |
| 128 | SQLite foreign-key checks passed. | PASS | The same eleven checks returned no foreign-key violations. |
| 129 | Git diff validation passed. | PASS | git diff --check and new-file whitespace scan clean. |
| 130 | CI updated where necessary. | PASS | CI includes deploy/test_setup.py after browser integration. Hosted run pending. |
| 131 | Installation guide completed. | PASS | deployment/install.md covers prerequisites, paths and lifecycle. |
| 132 | Beginner quick start completed. | PASS | deployment/onboarding.md includes activation, verification and first upload. |
| 133 | Node onboarding documented. | PASS | Node request and finish documented with transfer directions. |
| 134 | Administrator approval documented. | PASS | Separate local issuance and console approval steps explained. |
| 135 | Manual provisioning retained. | PASS | deployment/two-laptops.md retains manual setup with updated console controls. |
| 136 | Platform limitations documented. | PASS | Native and Docker limits in guide and platform table. |
| 137 | Service operation documented. | PASS | Service enablement, logs, mount guard and lingering documented. |
| 138 | Update procedure documented. | PASS | Compatible update, restart and identity checks documented. |
| 139 | Seven-laptop example updated. | PASS | Private LAN guide covers A through G, quotas, sleep and RF2. |
| 140 | Mermaid diagrams verified. | PASS | 78 of 78 diagrams rendered locally. |
| 141 | README updated. | PASS | Root README links guided source commands, architecture and limits. |
| 142 | Roadmap updated. | PASS | Roadmap distinguishes hardware acceptance, later phases and future sharing. |
| 143 | Engineering report completed. | PASS | This report records evidence and individual dispositions. |
| 144 | Outstanding physical acceptance documented. | PASS | Physical checklist linked and ten hardware requirements blocked. |
| 145 | Phase 10 readiness assessed. | PASS | Readiness conditional on physical evidence and hosted CI. |
| 146 | No mobile development introduced. | PASS | No Android or iOS implementation. |
| 147 | No unsupported production-readiness claims. | PASS | Development status and unverified operating conditions explicit. |
| 148 | No unauthorized scope expansion. | PASS | Changes confined to onboarding, deployment, UI, verification and documentation. |
| 149 | No unauthorized commit. | PASS | HEAD unchanged on main. |
| 150 | No unauthorized push. | PASS | No push performed. Working tree remains local. |
