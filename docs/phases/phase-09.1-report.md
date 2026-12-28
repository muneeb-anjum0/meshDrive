# Phase 9.1 browser architecture and application foundation

## Baseline and scope

Work started on clean `main` at `1c15d25e17e2761a1ebd79099bebe26146a70594` in muneeb-anjum0/meshDrive. The [Phase 8.3 report](phase-08.3-report.md) was committed after the supplied implementation baseline. GitHub confirmed successful [Phase 8.2](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52270679418) and [Phase 8.3](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52273629181) runs. Neither run covers these unpublished changes.

The README, workspace, lockfile, deployment scripts, API, protocol, SDK, architecture, threat model and earlier reports establish one trusted coordinator and seven Rust crates. No frontend manifest or application was present. The original browser proposal included illustrative routes absent from the actual router. The [matrix](../api/browser.md) records the implemented surface. Phase 8.3 was a limited control review. Its browser recommendations guided session management, request protection, presentation, transfers and administrative confirmations.

This milestone implements sign-in, session restoration, sign-out, routing, an authenticated snapshot and integration tests. Full workflows remain Phase 9.2. No changes to node behavior, cryptography, placement, repair policy, SQLite, bearer contracts, CLI or SDK were needed.

## System decisions

[ADR 0019](../adr/0019-browser-console.md) selects an optional coordinator-hosted console. A separate backend would duplicate deployment and trust responsibilities. Direct long-lived bearer use would complicate session management. The secure coordinator serves trusted static assets and reuses three data handlers through an explicit browser allowlist. Development uses Vite watch output and the same real TLS origin. The [runbook](../development/web.md) covers the disposable Compose cluster, browser CA trust, stopping services and production-style deployment.

The existing admin verifier handles login. Axum middleware enforces same-origin request policy, readiness and session checks. An in-memory table limits all devices to 16 sessions, each represented by a fresh opaque UUID in a Secure, HttpOnly, Strict host cookie. The table implements only the bounded lease policy, with no persistent store or new bearer format. Idle expiry defaults to 15 minutes. Data requests renew it within an absolute eight-hour limit. Probes do not renew sessions. Logout invalidates the current session. Restart invalidates all, including after credential replacement. Existing bearer endpoints remain separate.

The operation matrix covers 24 existing method and path combinations including public probes, plus six browser operations. It includes request formats, response types, statuses, errors, access and ownership. The [console design](../interfaces/web-ui-design.md) records the coordinator's authority, current routes and 9.2 administrative confirmation requirements.

## Web stack and implementation

Node 24.22.3 and npm 11.19.1 installed exact versions with a package lock. Node 24.22.3 is the tested minimum for this project. The local environment satisfies the packages' engine requirements. The [manifest](../../apps/web/package.json) lists all direct packages. No Rust dependency changed.

| Area | Dependencies and decision |
| --- | --- |
| UI | [React](https://react.dev/versions) and React DOM 19.3.1, Lucide React 1.96.0 for consistent icons. CSS variables and media queries cover this small shell without Tailwind or a runtime styling system. |
| Navigation and data | [React Router](https://reactrouter.com/start/declarative/installation) 8.5.5 handles nested paths. [TanStack React Query](https://tanstack.com/query/latest/docs/framework/react/installation) 5.109.0 owns the memory cache. |
| Compiler | TypeScript 6.0.3 with strict mode and noUncheckedIndexedAccess, [Vite](https://vite.dev/guide/) 8.4.6. Types for Node 24.19.5, React 19.3.4 and React DOM 19.3.0. |
| Checks | ESLint 10.17.0, @eslint/js 10.0.1, typescript-eslint 8.77.0, Prettier 3.10.3. |
| Tests | [Vitest](https://vitest.dev/guide/) 5.1.2, React Testing Library 16.3.3, jsdom 31.3.0 and [Playwright Test](https://playwright.dev/docs/intro) 1.66.1. |

Handwritten protocol types preserve wire names and nullable observations. A generation pipeline would need a complete maintained schema first. Session and summary responses receive runtime validation, including safe integer counters. The client distinguishes structured failures from transport, cancellation, timeout, invalid responses and ambiguous mutation outcomes. It does not retry mutations. Explicit retry and refresh control reads. Logout cancels queries and removes admin cache entries. A failed snapshot replaces old values with an error.

Under /console, the login guard restores the session before redirecting. The overview displays the coordinator host, storage mode, registered and eligible nodes, default replication, generations, replica observations, reservations and recovery counts. The displayed time records local retrieval. No fabricated capacity or activity is included. Files, nodes, transfers, repairs, activity and settings have clearly labelled future views. Unknown routes offer navigation back. Shared controls include loading, failures, an error boundary and a native logout dialog. Labels, keyboard focus, responsive navigation, reduced motion and textual statuses target WCAG 2.2 AA. No accessibility certification is claimed.

The transfer model separates preparation, sending, acknowledgement, commit, completion, definite failure, cancellation, uncertainty and verified integrity. The browser test submits a real File with a UTF-8 hex name and expected length, observes a 201 committed response and compares downloaded bytes and digest header. No independent browser hash, native atomic publication, large-file save workflow or percentage tracking is claimed. See the [transfer diagrams](../api/browser.md) for the intended streaming path.

## Verification

| Check | Observed result |
| --- | --- |
| npm ci, npm run format, npm run lint, npm run typecheck | Passed with 188 packages installed |
| npm test | 7 unit tests and 6 component tests passed |
| npm run build | Passed. Vite produced index.html, CSS and JS in apps/web/dist. |
| npm run dev with a temporary output directory | Watch mode produced a build before the watcher was stopped |
| npm audit | 189 packages audited including the project during clean installation, zero reported vulnerabilities |
| npm run test:e2e | Three distinct scenarios against disposable HTTPS Compose clusters. Browser results below. |
| cargo fmt --all -- --check | Passed |
| cargo check --workspace --locked | Passed |
| cargo clippy --workspace --all-targets --locked -- -D warnings | Passed |
| cargo test --workspace --locked | 123 passed, 0 failed, 0 ignored. Baseline 120 plus three browser policy tests. |
| Debug and release workspace builds with --locked | Both passed with Rust and Cargo 1.100.1 |
| cargo audit 0.23.0 | 1,695 advisories, 290 packages, zero reported vulnerabilities, one existing Chrono 0.4.45 warning |
| python3 -m py_compile deploy/demo.py | Passed |
| python3 deploy/test_cli.py -v | 15 passed |
| deploy/render_mermaid.py, Edge and Mermaid 11.12.0 | 67 of 67 SVG renders including eight new diagrams |
| git diff --check | Passed |

Unit checks cover response shapes, normalization, no replay, cancellation, formatting and upload outcomes. Component checks cover loading, redirects, token validation, empty state, expiry, network failure, unknown routes and blocked cookies. Rust tests exercise idle and absolute boundaries, rotation, bounded cleanup and request origin policy.

### Deployments

Each row ran python3 deploy/demo.py with the options shown. The harness checked the populated temporary database before cleanup.

| Options | Demo | Integrity | Foreign keys |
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

The nine database checks per category exclude the separate Playwright labs. The historical intermittent SQLx diagnostic remains unattributed. [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) remains visible pending the timestamp migration.

### Browser observations

Playwright Chromium Headless Shell 161.0.8219.4 and Microsoft Edge 159.0.4402.72 each passed all three scenarios on the final build. Both use Chromium. Fedora used Playwright's Ubuntu fallback build. The tests trust only the generated leaf public key via a test process exception. Normal browser CA enrollment was not automated.

1. Start the production build, reject an invalid token, sign in, verify three registered nodes and RF 2, reload a deep link, exercise 768 and 360 pixel layouts and sign out with dialog focus and reload checks.
2. Check cookie flags, separation of bearer and session routes, rejection of a missing browser header, request body and unsupported method handling, then round-trip a small binary body with a Unicode name.
3. Stop the coordinator, observe a connection error, restart, retry, require fresh login and observe four-second test idle expiry. The expected connection refusal is part of this scenario.

An early navigation assertion matched two links and was narrowed to the exact label. One Edge desktop capture lacked styling and one intermediate run timed out waiting for the initial login field. The cause was not established. Repeated startup checks and final suites passed. The suite now checks computed login layout, bounds action waits and records failed resource types. A static reload message remains if the app cannot start. Continue monitoring startup in hosted CI. Vite warned about third-party use-client directives in this client-only bundle. No server component behavior is required.

## CI, documentation and files

The [workflow](../../.github/workflows/ci.yml) keeps all 21 original steps and appends three. It pins [setup-node v7.2.0](https://github.com/actions/setup-node/releases/tag/v7.2.0) by SHA, configures npm caching against the lock, runs clean frontend checks and builds, then installs Playwright's Chromium shell and reuses the existing debug daemons. YAML parsing and comparison confirmed the original step sequence. Hosted verification of the new 24-step workflow remains pending.

Changed and new files, grouped by responsibility:

- Coordinator src directory: api.rs, api/web.rs, config.rs and startup.rs.
- apps/web: package.json, package-lock.json, tsconfig.json, eslint.config.js, vite.config.js, index.html and e2e/console.spec.ts.
- apps/web/src: main.tsx, api.ts, contracts.ts, auth.tsx, shell.tsx, components.tsx, format.ts, style.css, api.test.ts and app.test.tsx.
- Integration: deploy/demo.py, .github/workflows/ci.yml and .gitignore.
- Documentation: README.md, docs/index.md, docs/roadmap.md, docs/architecture/overview.md, docs/interfaces/web-ui-design.md, docs/security/threat-model.md, docs/adr/0019-browser-console.md, docs/api/browser.md, docs/development/web.md and this report.

## Acceptance criteria

The table assesses the local milestone. The package lock is included in the working tree. No files were staged, committed or published. Criterion 5 has no prior edits to preserve because onboarding found a clean tree.

| # | Criterion | Result | Evidence or scope |
| --- | --- | --- | --- |
| 1 | Correct repository identified | PASS | Repository history and hosted run links |
| 2 | Current branch verified | PASS | Repository history and hosted run links |
| 3 | Current baseline commit verified | PASS | Repository history and hosted run links |
| 4 | Previous hosted CI verified | PASS | Repository history and hosted run links |
| 5 | Existing uncommitted changes preserved | NOT APPLICABLE | Clean baseline |
| 6 | Existing architecture reviewed | PASS | Baseline review, ADR 0019 and operation matrix |
| 7 | Previous phase reports reviewed | PASS | Baseline review, ADR 0019 and operation matrix |
| 8 | Phase 8.3 recommendations reviewed | PASS | Baseline review, ADR 0019 and operation matrix |
| 9 | Existing frontend design reviewed | PASS | Baseline review, ADR 0019 and operation matrix |
| 10 | Actual coordinator API inspected | PASS | Baseline review, ADR 0019 and operation matrix |
| 11 | Browser architecture alternatives evaluated | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 12 | Selected architecture justified | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 13 | Architecture decision record created | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 14 | Coordinator authority preserved | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 15 | Browser trust boundaries documented | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 16 | Development architecture documented | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 17 | Production architecture documented | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 18 | Existing crate boundaries preserved | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 19 | Unnecessary service complexity avoided | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 20 | Existing deployment compatibility preserved | PASS | ADR 0019, opt-in configuration and nine lab runs |
| 21 | Frontend stack selected and justified | PASS | Locked npm installation and manifest |
| 22 | Dependency compatibility verified | PASS | Locked npm installation and manifest |
| 23 | Reproducible package installation established | PASS | Locked npm installation and manifest |
| 24 | Package lockfile committed to the working changes | PASS | Locked npm installation and manifest |
| 25 | Strict TypeScript configured | PASS | Web tooling, CSS and component checks |
| 26 | Linting configured | PASS | Web tooling, CSS and component checks |
| 27 | Formatting configured | PASS | Web tooling, CSS and component checks |
| 28 | Maintainable project structure established | PASS | Web tooling, CSS and component checks |
| 29 | Reusable application components established | PASS | Web tooling, CSS and component checks |
| 30 | No unnecessary dependencies introduced | PASS | Web tooling, CSS and component checks |
| 31 | Browser authentication mechanism documented | PASS | Axum module, Rust lease tests and Playwright |
| 32 | Functional login implemented | PASS | Axum module, Rust lease tests and Playwright |
| 33 | Server-side authentication authority preserved | PASS | Axum module, Rust lease tests and Playwright |
| 34 | Session creation implemented | PASS | Axum module, Rust lease tests and Playwright |
| 35 | Session validation implemented | PASS | Axum module, Rust lease tests and Playwright |
| 36 | Session expiration implemented | PASS | Axum module, Rust lease tests and Playwright |
| 37 | Logout implemented | PASS | Axum module, Rust lease tests and Playwright |
| 38 | Session invalidation implemented | PASS | Axum module, Rust lease tests and Playwright |
| 39 | Session renewal policy documented | PASS | Session policy, login and request checks |
| 40 | Restart behaviour documented | PASS | Session policy, login and request checks |
| 41 | Credential replacement behaviour documented | PASS | Session policy, login and request checks |
| 42 | Browser credential handling requirements satisfied | PASS | Session policy, login and request checks |
| 43 | Applicable browser request protection implemented | PASS | Session policy, login and request checks |
| 44 | Existing CLI authentication preserved | PASS | Bearer isolation, Python suite and workspace tests |
| 45 | Existing SDK authentication preserved | PASS | Bearer isolation, Python suite and workspace tests |
| 46 | Actual API inventory completed | PASS | Browser matrix and Rust routers |
| 47 | Browser integration matrix completed | PASS | Browser matrix and Rust routers |
| 48 | TypeScript contracts established | PASS | contracts.ts, api.ts and unit checks |
| 49 | Typed API integration layer implemented | PASS | contracts.ts, api.ts and unit checks |
| 50 | Structured error handling implemented | PASS | contracts.ts, api.ts and unit checks |
| 51 | Request cancellation supported | PASS | contracts.ts, api.ts and unit checks |
| 52 | Network failure handling implemented | PASS | Query policies, cancellation and interruption tests |
| 53 | Authentication state integrated | PASS | Query policies, cancellation and interruption tests |
| 54 | Read-only retry behaviour documented | PASS | Query policies, cancellation and interruption tests |
| 55 | Uncertain mutation outcomes handled appropriately | PASS | Query policies, cancellation and interruption tests |
| 56 | Server-state management established | PASS | Query policies, cancellation and interruption tests |
| 57 | Cache invalidation conventions established | PASS | Query policies, cancellation and interruption tests |
| 58 | Existing API compatibility preserved | PASS | Unchanged bearer handlers and regression runs |
| 59 | Login route implemented | PASS | Shell, route and browser tests |
| 60 | Authenticated application shell implemented | PASS | Shell, route and browser tests |
| 61 | Route-level authentication state handled | PASS | Shell, route and browser tests |
| 62 | Loading-state foundation implemented | PASS | Shell, route and browser tests |
| 63 | Error-state foundation implemented | PASS | Shell, route and browser tests |
| 64 | Not-found handling implemented | PASS | Shell, route and browser tests |
| 65 | Responsive navigation implemented | PASS | Shell, route and browser tests |
| 66 | Shared visual design tokens established | PASS | style.css |
| 67 | Initial overview retrieves real coordinator data | PASS | Cluster query, real lab and logout checks |
| 68 | No fabricated operational metrics | PASS | Cluster query, real lab and logout checks |
| 69 | Future pages clearly identified as incomplete | PASS | Cluster query, real lab and logout checks |
| 70 | Logout clears relevant application state | PASS | Cluster query, real lab and logout checks |
| 71 | Existing upload contract documented | PASS | Transfer contract and real round trip |
| 72 | Existing download contract documented | PASS | Transfer contract and real round trip |
| 73 | Browser transfer limitations documented | PASS | Transfer contract and real round trip |
| 74 | Transfer state model established | PASS | format.ts, unit tests and transfer diagrams |
| 75 | Commit acknowledgement distinguished from transfer progress | PASS | format.ts, unit tests and transfer diagrams |
| 76 | Uncertain operation outcomes represented accurately | PASS | format.ts, unit tests and transfer diagrams |
| 77 | Integrity verification claims accurately defined | PASS | format.ts, unit tests and transfer diagrams |
| 78 | Logical deletion semantics documented | PASS | Administrative requirements and unchanged storage |
| 79 | Node lifecycle presentation requirements documented | PASS | Administrative requirements and unchanged storage |
| 80 | No physical garbage collection introduced | PASS | Administrative requirements and unchanged storage |
| 81 | Semantic application structure established | PASS | Components, CSS and Playwright focus and viewport checks |
| 82 | Keyboard navigation supported | PASS | Components, CSS and Playwright focus and viewport checks |
| 83 | Accessible form labels implemented | PASS | Components, CSS and Playwright focus and viewport checks |
| 84 | Visible focus indicators implemented | PASS | Components, CSS and Playwright focus and viewport checks |
| 85 | Responsive shell verified | PASS | Components, CSS and Playwright focus and viewport checks |
| 86 | Development workflow documented | PASS | Development runbook and real Compose tests |
| 87 | Production frontend build works | PASS | Development runbook and real Compose tests |
| 88 | Production-style application serving works | PASS | Development runbook and real Compose tests |
| 89 | Browser TLS trust requirements documented | PASS | Development runbook and real Compose tests |
| 90 | Docker integration verified where applicable | PASS | Development runbook and real Compose tests |
| 91 | Frontend formatting passed | PASS | Clean npm verification |
| 92 | Frontend linting passed | PASS | Clean npm verification |
| 93 | Type checking passed | PASS | Clean npm verification |
| 94 | Frontend unit tests passed | PASS | Clean npm verification |
| 95 | Frontend component tests passed | PASS | Clean npm verification |
| 96 | Production build passed | PASS | Clean npm verification |
| 97 | Real browser login verified | PASS | Final Chromium and Edge runs |
| 98 | Real coordinator overview verified | PASS | Final Chromium and Edge runs |
| 99 | Browser logout verified | PASS | Final Chromium and Edge runs |
| 100 | Session expiration behaviour verified | PASS | Final Chromium and Edge runs |
| 101 | Coordinator unavailable behaviour verified | PASS | Final Chromium and Edge runs |
| 102 | Browser navigation verified | PASS | Final Chromium and Edge runs |
| 103 | Responsive layout verified | PASS | Final Chromium and Edge runs |
| 104 | Frontend dependency review completed | PASS | npm audit |
| 105 | Rust formatting passed | PASS | Rust verification table |
| 106 | Locked workspace compilation passed | PASS | Rust verification table |
| 107 | Strict Clippy passed | PASS | Rust verification table |
| 108 | Rust workspace tests passed | PASS | Rust verification table |
| 109 | Debug build passed | PASS | Rust verification table |
| 110 | Release build passed | PASS | Rust verification table |
| 111 | Rust dependency review completed | PASS | Rust verification table |
| 112 | Python CLI integration tests passed | PASS | Regression and deployment results |
| 113 | Native deployment demonstrations passed | PASS | Regression and deployment results |
| 114 | Docker deployment demonstrations passed | PASS | Regression and deployment results |
| 115 | Historical compatibility demonstrations passed | PASS | Regression and deployment results |
| 116 | SQLite integrity checks passed | PASS | Regression and deployment results |
| 117 | SQLite foreign-key checks passed | PASS | Regression and deployment results |
| 118 | Existing CLI behaviour preserved | PASS | Regression and deployment results |
| 119 | Existing SDK behaviour preserved | PASS | Regression and deployment results |
| 120 | Frontend CI verification configured | PASS | Workflow comparison and Node pin |
| 121 | Existing CI verification stages preserved | PASS | Workflow comparison and Node pin |
| 122 | Workflow changes reviewed | PASS | Workflow comparison and Node pin |
| 123 | Architecture documentation updated | PASS | ADR, console design, matrix, runbook and threat model |
| 124 | Authentication documentation completed | PASS | ADR, console design, matrix, runbook and threat model |
| 125 | Session lifecycle documentation completed | PASS | ADR, console design, matrix, runbook and threat model |
| 126 | Browser API matrix documented | PASS | ADR, console design, matrix, runbook and threat model |
| 127 | Development instructions completed | PASS | ADR, console design, matrix, runbook and threat model |
| 128 | Deployment instructions completed | PASS | ADR, console design, matrix, runbook and threat model |
| 129 | Browser transfer design documented | PASS | ADR, console design, matrix, runbook and threat model |
| 130 | Relevant threat model updated | PASS | ADR, console design, matrix, runbook and threat model |
| 131 | Mermaid diagrams verified | PASS | 67 SVG renders |
| 132 | Engineering report completed | PASS | This report |
| 133 | Git diff validation passed | PASS | Whitespace check |
| 134 | Remaining limitations documented | PASS | Browser observations and readiness |
| 135 | Phase 9.2 readiness supported by evidence | PASS | Browser observations and readiness |
| 136 | Existing storage formats unchanged | PASS | Working tree scope and Git status |
| 137 | Existing replication semantics unchanged | PASS | Working tree scope and Git status |
| 138 | Existing encryption architecture preserved | PASS | Working tree scope and Git status |
| 139 | Existing database guarantees preserved | PASS | Working tree scope and Git status |
| 140 | Existing recovery semantics preserved | PASS | Working tree scope and Git status |
| 141 | No unrelated product functionality introduced | PASS | Working tree scope and Git status |
| 142 | No unsupported production-readiness claims | PASS | Working tree scope and Git status |
| 143 | No complete Phase 9.2 implementation | PASS | Working tree scope and Git status |
| 144 | No Phase 10 implementation | PASS | Working tree scope and Git status |
| 145 | No unauthorized Git publication | PASS | Working tree scope and Git status |

**Totals** 144 PASS, 0 FAIL, 0 BLOCKED and 1 NOT APPLICABLE.

## Readiness for Phase 9.2

Phase 9.1 is complete locally. The next milestone can extend the narrow browser allowlist as workflows and validation tests are added. It still needs file management, transfer progress and reconciliation, node administration, protection and repair views, supported settings, activity scope and accessibility evaluation. No general event feed or physical deletion endpoint exists. Independent browser integrity verification and cross-browser save behavior remain open. This work does not establish production readiness or complete Phase 9.
