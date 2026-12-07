# Web UI Design & Feature Parity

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
