# Web UI Design & Feature Parity

## Phase 9.1 implementation

[ADR 0019](../adr/0019-browser-console.md) defines the trust boundary. The [browser operation matrix and transfer design](../api/browser.md) take precedence over illustrative endpoints in the historical proposal below. See [development and deployment](../development/web.md).

React Router uses the /console base. /login restores or starts a session. / displays the authenticated overview. /files, /nodes, /transfers, /repairs, /activity and /settings identify planned Phase 9.2 work. Unknown paths show a return link. The coordinator has no general events feed or physical collection operation. Do not fabricate either.

```mermaid
flowchart LR
  Route[Route] --> Gate[Session query]
  Gate -->|Anonymous| Login[Login form]
  Gate -->|Authenticated| Shell[Shell]
  Shell --> Query[Cluster query]
  Query --> Client[Typed fetch client]
  Client -->|Validated response| Cache[Memory cache]
  Cache --> View[Overview snapshot]
  Client -->|Expired| Gate
  Client -->|Failed| Error[Error and manual retry]
```

The [web package](../../apps/web/src) separates contracts, HTTP handling, authentication, presentation, formatting and entrypoint. Query keys are [session] and [admin, cluster]. Future keys should include resource, identifier and list parameters under admin. No persisted cache. The session query runs on mount, focus and at the reported deadline. It does not renew the lease. Cluster data loads on view entry and explicit refresh. The timestamp is a client observation. No continuous health polling or synthetic charts. Errors replace stale metrics. Sign-out cancels queries and drops administrative data. Expiry removes the shell. Invalidate affected keys on confirmed mutations. Reconcile uncertain results before showing fresh status.

The JSON client uses same-origin fetch, a ten-second deadline, cancellation, runtime checks on used responses and no automatic retries. Manual retry is for reads. Keep long-running transfers separate from that JSON deadline. Contract types are handwritten from the protocol. No machine-readable schema currently owns all the endpoints. Preserve unknown values as unknown, validate safe integers before rendering and extend real fixture tests alongside changes.

Use React text nodes for filenames, identifiers, search results, node names, repair and transfer descriptions. Avoid HTML injection and raw diagnostics. Use binary capacity units, local display dates from original strings, elapsed durations, compact identifiers with full values available in detail views and explicit RF labels. Never change persisted timestamps. Distinguish unavailable, missing, corrupt and retired. Use textual labels, visible focus, labelled controls, status and alert roles, reduced motion and native dialogs with keyboard dismissal and focus return. Target WCAG 2.2 AA. No conformance claim is made.

### Phase 9.2 administrative requirements

| Action | Required presentation |
| --- | --- |
| Rename | Show the file ID, old and proposed name and the confirmed returned metadata. |
| Delete | Confirm logical deletion. Physical generations may remain shared and retained. |
| Register node | Confirm identity, endpoint and failure domain. Use an operator-provisioned credential reference only. Never collect node secrets. |
| Drain | Show requested intent, dependencies, outstanding work and blocked counts until refreshed. |
| Cancel drain | Show the returned intent. Do not promise to undo completed copies. |
| Retire | Require confirmation and coordinator approval. A pending request is not retirement. |
| Evaluate repair | Explain that evaluation may enqueue work. Refresh job and protection state before claiming recovery. |
| Verify file | Show the returned integrity status and replica observations separately from availability. |

## Historical proposal

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Information Architecture & Pages

Visual style: restrained, high-clarity infrastructure console (light & dark themes, responsive layout, keyboard-navigable, WCAG AA contrast, no fabricated metrics or decorative bloat).

| Route / View | Primary User Goal | Key Data & Operations | API Endpoints |
|---|---|---|---|
| **Overview** | Assess cluster health & capacity at a glance | Healthy/offline nodes, logical vs physical vs reserved bytes, dedup savings, RF policy, under-replicated count, active transfers | `GET /cluster`, `/cluster/capacity`, `/nodes`, `/replication`, `/transfers` |
| **Files** | Browse, upload, download, inspect, manage files | Search/filter/sort table, drag-and-drop multi-file upload, inspect manifest & replicas, rename, logical delete (confirm modal), verify | `GET/POST /files`, `GET/PATCH/DELETE /files/{id}`, `/download`, `/verify` |
| **Storage Nodes** | Monitor & manage storage nodes | Node table (intent, health, quota, used, last healthy check), enroll node modal, drain/retire with safety confirmations | `GET/POST /nodes`, `GET /nodes/{id}`, `/drain`, `/retire` |
| **Transfers** | Track real upload stages & errors | Polled transfer stages (`Uploading` → `Processing` → `Replicating` → `Verifying` → `Committing` → `Completed`/`Failed`) | `GET /transfers`, `/transfers/{id}` |
| **Replication & Repair** | Monitor durability & trigger repair | Desired RF, under-replicated/unrecoverable counts, repair job queue & errors, manual repair trigger | `GET /replication`, `GET/POST /repairs` |
| **Activity** | Audit cluster events | Filterable event stream (health changes, uploads, repairs, integrity failures) | `GET /events` |
| **Settings** | Auth, coordinator info, safe maintenance | Session logout, cluster config summary, GC dry-run preview & confirmed execution (never exposes `master.key`) | `POST /auth/logout`, `GET /cluster`, `POST /maintenance/gc/*` |

- **States Required on Every View:** Loading skeleton, Empty state, Error banner with retry, and Degraded-cluster warning banner when nodes are `OFFLINE` or chunks are `UNRECOVERABLE`.
- **Transfer Progress:** Uses `GET /api/v1/transfers/{id}` polling (no WebSockets/SSE needed for MVP) combined with XHR upload progress for client→coordinator bytes, never simulated with timers.

---

## 2. CLI / Web UI / API Feature Parity Matrix

| Operation | Backend API | CLI (`meshdrive`) | Web UI | Notes |
|---|---|---|---|---|
| Login / Logout | `POST /auth/login`, `/logout` | `login`, `logout` | Login page / Logout button | Bearer token (CLI) vs Cookie+CSRF (UI) |
| Cluster status & capacity | `GET /cluster`, `/cluster/capacity` | `status` | Overview page | Identical backend metrics |
| List / Add / Inspect / Drain / Retire node | `/nodes*` | `node list/add/inspect/drain/retire` | Storage Nodes page | Destructive actions require confirmation |
| Upload / Download / List / Inspect / Rename / Delete file | `/files*` | `upload`, `download`, `files *` | Files page | CLI download does atomic temp-file + BLAKE3 check; browser uses native download |
| Verify file integrity | `POST /files/{id}/verify` | `verify <id>` | File inspector Verify button | — |
| View active transfers | `GET /transfers*` | Progress bar on `upload` | Transfers page | — |
| Replication status & Repair jobs/run | `/replication`, `/repairs` | `replication status`, `repair list/run` | Replication & Repair page | — |
| Operational events | `GET /events` | `events` | Activity page | — |
| GC dry-run & execute | `/maintenance/gc/*` | `maintenance gc --dry-run/--execute` | Settings maintenance panel | Both require explicit confirmation |
| Local host/CLI bootstrap | N/A | `init`, `config show` | N/A (CLI-only exception) | OS-local configuration |
