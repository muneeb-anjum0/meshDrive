# Phase 9.2 engineering report

## Baseline and scope

The working tree started clean on main at `dbca12f3acf1f4bc0c8f241c67d357f8dd6a09e0`. The [Phase 9.1 hosted run](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52276305156) concluded successfully for that commit. The local changes implement the supported management workflows. Hosted verification of these changes is pending publication. No workflow definitions changed.

The console retains Vite, strict TypeScript, React Router, TanStack Query and plain CSS. Axum serves the build on the existing HTTPS listener. The only Rust change expands the protected router in `api/web.rs`. The existing handlers remain responsible for admission, storage and state transitions. There are no schema, encryption, replication, CLI or SDK changes.

## Routes and operator decisions

All routes below are relative to `/console/`. Direct navigation restores the session before showing administrative data.

| Route | Data and actions | Interpretation |
| --- | --- | --- |
| login | Administrator sign-in, restoration and expiry | The browser sends the bearer at sign-in. The coordinator manages the session. |
| / | Cluster summary, freshness, warnings, node links, manual refresh | A client timestamp marks the last successful summary. A warning replaces connected status after one minute. The topology shows up to five returned nodes. |
| files | Search, ten-row pages, page sorting, details, manifest, verify, upload, download, rename, delete | Search is server-side. Verification shows chunk and replica evidence. Deletion removes the logical entry. Shared chunks can remain. |
| nodes | Registration, health, intent, quota, failure domain, drain progress, cancellation and retirement | Operators provision credentials separately. Registration uses a reference. Retirement requires a positive coordinator verdict, confirmation and server recheck. Cancelling drain leaves completed copies intact. |
| repairs | Replication counts, job filter, cursor pages, attempt details, generation protection and placement observations | Receipts, availability, missing data, corruption and recent verification are distinct. Evaluation may enqueue work. Inspect subsequent results before declaring recovery. |
| transfers | Durable upload history, page filter and details | Open a record by ID. Browser tasks appear separately. The coordinator has no equivalent durable download history. |
| activity | Recent upload records, first five jobs by ID and up to ten node observations | Three independent reads cannot provide a complete or ordered audit log. |
| settings | Origin, browser, lease at last check, deployment mode, default replication and logout | Configuration is read-only. |

### Contract and session handling

The [operation matrix](../api/browser.md) records methods and response shapes. Added browser routes cover file listing and metadata operations, verification, node enrollment and inspection, uploads history, and the recovery router. Adding future recovery routes requires reviewing browser exposure too. Browser session, summary and binary transfer routes remain. The bearer API continues to require independent authorization.

The coordinator checks the browser header, request origin and session. The cookie remains Secure, HttpOnly and SameSite Strict. Focus and deadline probes check the lease. A 401 removes authenticated views and their cached data. Already admitted work can finish after expiry. Check authoritative records after signing in again.

`contracts.ts` uses explicit guards and Zod schemas derived manually from protocol fields. Identifiers, nullable observations, timestamps and safe integer counts are checked. Values beyond JavaScript's safe range fail validation. Unexpected closed states produce an error. Display-only observations can use neutral text. The cache key contains the administrative path including search, offset or cursor. Confirmed changes invalidate administrative views. Mutations wait for validated responses and are never automatically replayed. Errors distinguish input, missing resources, conflict, unavailable service, expiry and uncertain writes. JSON deadlines are 15 seconds, or 120 seconds for verification.

### File transfers

The session shell owns a serial, in-memory queue. A picker or drop adds File objects. XMLHttpRequest sends raw bytes with the hex UTF-8 name, expected size and optional replication factor. Measured progress and acknowledgement are separate. A 201 or replay 200 must contain valid committed metadata with matching name and length and sufficient requested copies. This check does not independently hash the upload. The console supplies no idempotency key. After a lost response, compare durable transfers and file details. The response contains no upload ID and filenames can repeat. An unresolved outcome needs operator judgement.

Download checks the advertised length and digest against metadata, counts bytes and incrementally hashes the response with BLAKE3. It offers an octet-stream Blob only after a match. The payload cap is 64 MiB and runtime copies may require additional memory. The browser controls final saving. Use the CLI for larger downloads, no-clobber publication or directory synchronization. Both transfer paths have ten-minute deadlines. Cancellation stops local work. Reloading or signing out loses the local queue.

## Design and visual review

The [design guide](../interfaces/web-ui-design.md) documents the tokens and interactions. White panels, system typography, tabular numbers, blue actions and square SVG illustrations keep operational data prominent. A two-step card lift, corner squares, a one-pixel button press, row highlights and a stepped loader provide feedback. Reduced motion disables animations and transitions.

Reviewed 23 real Chromium captures covering login, overview, empty and populated files, upload, verification details, nodes, node detail, drain, retirement, generation protection, repair list and detail, transfers, activity, settings, mobile navigation, loading, interruption and four file layouts. The desktop, laptop, tablet and mobile sizes were 1600×960, 1280×800, 768×920 and 360×740. The test checked document overflow. Inspection led to stacked mobile rows, a single connection label, better digest wrapping and a sticky dialog heading. An early job screenshot revealed a mismatched nested response and a page-wide assertion. The final parser reads flattened fields and the assertion targets the dialog.

Keyboard checks covered login focus, opening a dialog with Enter, Escape, focus restoration and sign-out confirmation. Inputs have labels and errors use alerts. Calculated contrast against white was 17.21:1 for ink, 6.00:1 for muted text, 6.17:1 for primary blue and 4.82:1 for focus blue. These checks cover selected combinations. Screen readers, OS high contrast, physical touch devices, full keyboard traversal and WCAG conformance remain unverified.

## Verification evidence

| Procedure | Local result |
| --- | --- |
| npm ci, format, lint, typecheck, test and build | Locked install and checks passed. Vitest passed 28 tests across four files. Vite emitted non-fatal dependency warnings about module-level use-client directives. |
| Visual regression | Generated and inspected four local anonymous login references. All four comparisons passed in Chromium. These references are local and require review before reuse. |
| Rust | Workspace formatting, locked check, strict all-target Clippy, locked tests and locked debug and release builds passed. Final test total was 123 passed, zero failed or ignored. |
| CLI | All 15 tests in `python3 deploy/test_cli.py -v` passed. |
| Deployment | All nine invocations of `python3 deploy/demo.py` passed. Each reported successful SQLite integrity and foreign-key checks. |
| Dependencies | npm audit reported zero vulnerabilities. cargo audit scanned 290 dependencies and reported the existing unmaintained Chrono 0.4.45 warning [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543). No fixed version was offered. |
| Documentation | The local Edge renderer processed 69 of 69 Mermaid diagrams including the two new workflow diagrams. |

The nine deployment arguments were the default invocation, `--recovery`, `--cli`, `--docker`, `--docker --recovery`, `--docker --cli`, `--rf1`, `--legacy` and `--legacy --docker`. All ran against disposable state. The web lab can defer the third enrollment for a real UI registration. Normal startup is unchanged.

An initial Rust run failed in `real_tcp_http_upload_download_and_midstream_corruption_abort`. The client saw an incomplete message during send before the expected body failure. Five focused reruns and subsequent workspace runs passed unchanged. The intermittent behavior needs follow-up. One browser setup also lost a stylesheet on a Docker network change. The harness reloads initial navigation only when Chromium reports that network change. The application does not replay writes.

The new pinned runtime dependencies are `@noble/hashes` 2.5.1 for incremental BLAKE3 and `zod` 4.6.7 for runtime contracts. The lockfile adds those two packages. The empty BLAKE3 reference vector, wrong digest, interrupted and oversized streams and a real Unicode download were checked. No Rust dependency changed.

### Real browser integration

Playwright passed 10/10 scenarios in bundled Chromium 161.0.8219.4 and 10/10 in Microsoft Edge 159.0.4402.72. Both use Chromium. Firefox, WebKit and manual CA installation were outside the run. The production bundle used a fresh secure Compose cluster and a test-only leaf key pin per run. The [specification](../../apps/web/e2e/console.spec.ts) runs in order. The evidence table uses B1 through B10 for these scenarios.

1. B1 enrolls a provisioned node using its coordinator credential reference.
2. B2 checks invalid and valid login, node observations, restoration, responsive navigation and logout.
3. B3 checks the cookie, bearer separation, required header, session method and body rules and a binary round trip.
4. B4 exercises Unicode upload, search, inspection, verification, download byte comparison, rename, logical delete, missing file, transfer detail, activity and settings.
5. B5 exercises drain, blocked retirement, protection evaluation, job inspection, state filtering, placement observations, cancellation and safe retirement.
6. B6 drops the response after a successful coordinator commit, checks a single dispatch and finds the durable record.
7. B7 checks keyboard focus, reduced motion, white background and viewport widths.
8. B8 drops and clears a file, then cancels a pending download before a save.
9. B9 submits eleven files, sorts a page and navigates forward and back.
10. B10 stops and restarts the coordinator, retries the read and checks session loss, idle expiry and a delayed upload rejected with 401. The delay occurs before admission.

## Readiness and deferred work

Ready for Phase 10 planning after review. Run hosted CI on publication and follow up the intermittent TCP test, dependency maintenance, browser diversity, assistive technology and large download support. The original [Phase 8.3 register](phase-08.3-report.md) remains relevant. Local verification covers the stated paths and fixtures. It provides no general security or durability guarantee. No Phase 10 work, commit, push or branch change occurred.

## Modified files

- `.gitignore`
- `README.md`
- `apps/web/e2e/console.spec.ts`
- `apps/web/package-lock.json`
- `apps/web/package.json`
- `apps/web/src/api.ts`
- `apps/web/src/auth.tsx`
- `apps/web/src/components.tsx`
- `apps/web/src/contracts.ts`
- `apps/web/src/shell.tsx`
- `apps/web/src/style.css`
- `apps/web/tsconfig.json`
- `crates/meshdrive-coordinator/src/api/web.rs`
- `deploy/demo.py`
- `docs/api/browser.md`
- `docs/architecture/overview.md`
- `docs/development/web.md`
- `docs/index.md`
- `docs/interfaces/web-ui-design.md`
- `docs/roadmap.md`
- `docs/security/threat-model.md`
- `docs/testing/test-strategy.md`
- `apps/web/playwright.visual.ts`
- `apps/web/src/actions.test.tsx`
- `apps/web/src/binary.ts`
- `apps/web/src/data.ts`
- `apps/web/src/evidence.tsx`
- `apps/web/src/files.tsx`
- `apps/web/src/nodes.tsx`
- `apps/web/src/operations.tsx`
- `apps/web/src/queue.tsx`
- `apps/web/src/workflows.test.ts`
- `apps/web/visual/login.spec.ts`
- `docs/phases/phase-09.2-report.md`

## Acceptance criteria

140 PASS, 0 FAIL, 0 BLOCKED, 0 NOT APPLICABLE. Each status is scoped to the evidence shown. Visual judgements use manual inspection. Absence and preservation criteria use source comparison and the indicated regression checks. Accessibility results cover the listed interactions only.

| # | Criterion | Status | Evidence |
| --- | --- | --- | --- |
| 1 | White theme consistent throughout. | PASS | B2 and B7, white canvas across captures |
| 2 | Professional minimal visual language. | PASS | Manual review of shell, login and management lists |
| 3 | Recognizable but restrained pixel influence. | PASS | SVG disk stack, topology and corner squares |
| 4 | Readable typography. | PASS | System text and tabular data reviewed at four widths |
| 5 | Consistent component spacing. | PASS | Reviewed panel and form spacing in captures |
| 6 | Consistent card styles. | PASS | Compared metrics and node cards |
| 7 | Button hover feedback. | PASS | B4 checks computed primary hover color |
| 8 | Button pressed feedback. | PASS | B4 checks pressed transform |
| 9 | List hover feedback. | PASS | B4 checks row highlight |
| 10 | Subtle card entrance motion. | PASS | Card entrance reviewed in CSS and normal-motion browser run |
| 11 | Pixel-inspired loaders. | PASS | Loading capture and stepped square animation |
| 12 | Reduced-motion support. | PASS | B7 checks disabled motion |
| 13 | Responsive navigation. | PASS | B2 opens mobile menu and navigates |
| 14 | No unreadable pixel fonts. | PASS | System type and monospace identifiers |
| 15 | No excessive decorative animation. | PASS | Motion review of short entrances and loading-only loop |
| 16 | Accessible focus states. | PASS | B2 and B7 focus checks |
| 17 | Contrast reviewed. | PASS | Selected foreground ratios above |
| 18 | Real screenshots inspected. | PASS | 23 real captures reviewed |
| 19 | No visual overflow in tested viewports. | PASS | Document width assertions and stacked mobile rows |
| 20 | No fabricated UI metrics. | PASS | B2 checks node count and replication against lab |
| 21 | Real file listing. | PASS | B4 and B9 |
| 22 | Search. | PASS | B4 Unicode search and B9 batch search |
| 23 | Pagination. | PASS | B9 navigates two pages |
| 24 | Supported sorting. | PASS | B9 checks page-local name order |
| 25 | File inspection. | PASS | B4 metadata and B5 manifest |
| 26 | Unicode filename support. | PASS | B3 and B4 compare names |
| 27 | Upload workflow. | PASS | B4 and B9 commit files |
| 28 | Actual upload progress or accurate indeterminate state. | PASS | XHR event counters and acknowledgement stages exercised by B4 |
| 29 | Upload commitment validation. | PASS | Receipt tests reject mismatched metadata |
| 30 | Uncertain upload handling. | PASS | B6 retains the uncertain result |
| 31 | Download workflow. | PASS | B4 compares saved bytes |
| 32 | Download interruption handling. | PASS | Interrupted stream unit test and B8 |
| 33 | Correct integrity claims. | PASS | Empty digest vector, wrong digest and B4 |
| 34 | Rename. | PASS | B4 and identity checks in workflows.test.ts |
| 35 | Logical deletion. | PASS | B4 removes the entry |
| 36 | Delete confirmation. | PASS | B4 checks retention warning and confirmation |
| 37 | File verification. | PASS | B4 returns VALID |
| 38 | File-specific error states. | PASS | B4 checks missing-file dialog |
| 39 | Meaningful empty states. | PASS | B2 first use and B4 empty search |
| 40 | API compatibility preserved. | PASS | B3 and unchanged CLI integration |
| 41 | Real node listing. | PASS | B1 and B5 inventory |
| 42 | Node inspection. | PASS | B5 node detail |
| 43 | Health representation. | PASS | Node capture and B2 overview |
| 44 | Operational intent representation. | PASS | B5 checks DRAINING and ACTIVE |
| 45 | Capacity representation. | PASS | Quota and allocatable observations inspected on node cards |
| 46 | Registration. | PASS | B1 enrollment |
| 47 | Drain initiation. | PASS | B5 starts drain |
| 48 | Drain inspection. | PASS | B5 reads dependency counts |
| 49 | Drain cancellation. | PASS | B5 cancels drain |
| 50 | Retirement. | PASS | B5 retires eligible node |
| 51 | Retirement confirmation. | PASS | B5 checks disabled state and separate confirmation |
| 52 | Accurate operation feedback. | PASS | B1 and B5 check returned identity or intent |
| 53 | No invented telemetry. | PASS | Compared dashboard with lab observations |
| 54 | No browser node-secret collection. | PASS | B1 reference field and enrollment request review |
| 55 | Coordinator remains authoritative. | PASS | B5 retirement gate and coordinator deployment tests |
| 56 | Replication overview. | PASS | B2 and B5 protection panels |
| 57 | Under-replication visibility. | PASS | Reviewed under-replicated count in repairs capture |
| 58 | Missing and corrupt replica distinction. | PASS | Separate missing and corrupt counts in evidence.tsx and captured panel |
| 59 | Verification freshness represented. | PASS | Recent verification count in protection panel |
| 60 | Repair job listing. | PASS | B5 follows a real job link |
| 61 | Repair job inspection. | PASS | B5 checks attempts inside the dialog |
| 62 | Supported filtering. | PASS | B5 uses the state filter |
| 63 | Supported pagination. | PASS | Component test advances after job 29 and returns |
| 64 | Protection inspection. | PASS | B5 follows manifest generation |
| 65 | Protection evaluation. | PASS | B5 checks evaluation response |
| 66 | Accurate repair semantics. | PASS | Evaluation wording and subsequent job read in B5 |
| 67 | Blocked repair presentation. | PASS | Blocked job fixture shows capacity error and paging |
| 68 | No fabricated recovery state. | PASS | B5 and recovery demos |
| 69 | Transfer listing. | PASS | B4 and B6 durable records |
| 70 | Transfer inspection. | PASS | B4 committed file link |
| 71 | Accurate durable transfer states. | PASS | All six states and unknown response tested in workflows.test.ts |
| 72 | Browser-local and server states distinguished. | PASS | B6 compares local uncertainty with durable upload |
| 73 | Uncertain outcomes represented. | PASS | B6 and duplicate submission component test |
| 74 | Activity page uses genuine records. | PASS | B4 checks uploaded name on Activity |
| 75 | No invented events endpoint. | PASS | Route inventory and three underlying reads inspected |
| 76 | Settings reflects actual capabilities. | PASS | B4 checks deployment mode |
| 77 | Session information visible. | PASS | Settings capture shows lease and check time |
| 78 | Logout preserved. | PASS | B2 confirms logout and reload |
| 79 | No unsupported settings mutations. | PASS | Settings action inventory reviewed |
| 80 | No physical garbage-collection controls. | PASS | Route and control inventory reviewed |
| 81 | Existing frontend foundation preserved. | PASS | Existing app tests, strict build and B2 |
| 82 | Existing login and sessions preserved. | PASS | B2, B3 and B10 |
| 83 | Browser allowlist extended appropriately. | PASS | Protected router diff and B1 through B6 |
| 84 | Server-side authorization preserved. | PASS | B10 expired POST and Rust session tests |
| 85 | Origin checks preserved. | PASS | Rust origin test and B3 |
| 86 | TypeScript contracts accurate. | PASS | Real responses, flattened job and nullable fixtures |
| 87 | Runtime response validation. | PASS | Invalid response and unknown state tests |
| 88 | Query invalidation appropriate. | PASS | Cache isolation unit test and B4 refreshes |
| 89 | No automatic ambiguous mutation retries. | PASS | B6 counts one dispatch |
| 90 | Cancellation supported. | PASS | B8 and read cancellation unit test |
| 91 | Loading states implemented. | PASS | B7 and loading capture |
| 92 | Error states implemented. | PASS | B10 and interruption capture |
| 93 | Empty states implemented. | PASS | B2 and B4 |
| 94 | Accessible dialogs. | PASS | Named dialog test and B7 Escape and focus return |
| 95 | Accessible forms. | PASS | Label-based actions in B1, B2 and B4 |
| 96 | Keyboard navigation. | PASS | B7 Enter and Escape |
| 97 | Component reuse. | PASS | Shared actions, pagers, facts and evidence exercised across views |
| 98 | Strict TypeScript passes. | PASS | npm run typecheck |
| 99 | ESLint passes. | PASS | npm run lint |
| 100 | Formatting passes. | PASS | npm run format |
| 101 | Frontend unit tests pass. | PASS | API and workflow suites passed |
| 102 | Component tests pass. | PASS | App and action suites passed |
| 103 | Production build passes. | PASS | Vite production build |
| 104 | Real browser tests pass. | PASS | B1 through B10 on both browsers |
| 105 | Dependency review completed. | PASS | Locked install, npm and Rust audit review |
| 106 | Rust formatting passes. | PASS | cargo fmt --all -- --check |
| 107 | Locked compilation passes. | PASS | cargo check --workspace --locked |
| 108 | Strict Clippy passes. | PASS | All targets with warnings denied |
| 109 | Rust workspace tests pass. | PASS | 123 passed on final run |
| 110 | Debug build passes. | PASS | Locked workspace build |
| 111 | Release build passes. | PASS | Locked release build |
| 112 | Python CLI tests pass. | PASS | 15 CLI tests |
| 113 | Nine deployment scenarios pass. | PASS | Nine invocations listed above |
| 114 | Nine SQLite integrity checks pass. | PASS | Nine integrity confirmations |
| 115 | Nine SQLite foreign-key checks pass. | PASS | Nine foreign-key confirmations |
| 116 | Existing CLI contracts preserved. | PASS | CLI tests and both CLI demos |
| 117 | Existing SDK contracts preserved. | PASS | Unchanged SDK and workspace tests |
| 118 | Existing storage formats preserved. | PASS | Unchanged storage code and both legacy demos |
| 119 | Existing encryption architecture preserved. | PASS | Unchanged encryption code and secure demos |
| 120 | Existing replication semantics preserved. | PASS | RF1 and replicated scenarios |
| 121 | Existing database guarantees preserved. | PASS | No migrations and nine consistency checks |
| 122 | Existing recovery semantics preserved. | PASS | Both recovery demos and B5 |
| 123 | Authenticated browser integration verified. | PASS | Temporary secure clusters in both runs |
| 124 | Existing bearer API remains independent. | PASS | B3 rejects cookie-only bearer access |
| 125 | Git diff validation passes. | PASS | git diff --check and new-file whitespace scan |
| 126 | Documentation updated. | PASS | README, index, architecture, development and roadmap |
| 127 | New browser endpoints documented. | PASS | Browser method and suffix matrix |
| 128 | Design system documented. | PASS | Design guide tokens and components |
| 129 | Animation behaviour documented. | PASS | Design guide timings and motion preference |
| 130 | Accessibility limitations documented. | PASS | Visual review scope above |
| 131 | Browser transfer limitations documented. | PASS | Transfer limits in development-facing docs and UI |
| 132 | Activity limitations documented. | PASS | Activity scope in route inventory |
| 133 | Actual test evidence recorded. | PASS | Local results recorded above |
| 134 | Visual review evidence recorded. | PASS | Capture list and corrections above |
| 135 | Mermaid diagrams verified. | PASS | 69 diagrams rendered |
| 136 | Engineering report completed. | PASS | This report and evidence matrix |
| 137 | Outstanding concerns documented. | PASS | Readiness and deferred work section |
| 138 | Readiness for Phase 10 assessed. | PASS | Planning recommendation above |
| 139 | No Phase 10 implementation. | PASS | Working tree scope reviewed |
| 140 | No unauthorized Git publication. | PASS | main and baseline HEAD unchanged |
