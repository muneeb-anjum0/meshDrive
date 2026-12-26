# Client REST API Specification (`/api/v1/`)

## Phase 6 implementation

Secure clients verify the coordinator certificate and use HTTPS with the admin bearer. Verification includes replicas.authentication_failed for failed authenticated decodes. See [secure operation](../security/secure-cluster.md).

Admin bearer authentication protects GET /api/v1/cluster, GET and POST /api/v1/nodes and GET /api/v1/nodes/{id}. Enrollment requires expected_node_id, display_name, endpoint_url and outbound_credential_ref pointing to state_dir/credentials/<UUID>. failure_domain is optional.
Use `?replication_factor=2`, `X-Replication-Factor` or `X-MeshDrive-Replication-Factor`. Values must agree. Remote uploads accept 1 through 5, default 2. Local uploads accept only 1. Insufficient destinations return 507. Idempotency keys include the effective RF in request matching.

`GET /api/v1/cluster` reports the default and a `replication` aggregate. File metadata retains its own effective RF. `POST /api/v1/files/{id}/verify` returns file status plus `replicas` totals across manifest entries, including repeated entries. `below_requirement` counts entries short of verified copies. An intact file can have degraded replicas. `UNAVAILABLE` covers inconclusive exhaustion. See [accounting and observation semantics](../architecture/replication-placement.md).

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Conventions & Contract Strategy

- **Base Path:** `/api/v1/` (plus `/health` and `/ready` at root).
- **Authentication:**
  - **CLI:** `Authorization: Bearer <admin_token>`
  - **Browser:** `HttpOnly; SameSite=Lax; Path=/` session cookie + `X-CSRF-Token` header on state-changing methods (`POST`, `PATCH`, `DELETE`).
- **Timestamps:** RFC 3339 UTC strings (`2026-12-07T18:00:00Z`).
- **Pagination:** Cursor or `?limit=50&offset=0` (bounded `limit <= 200`).
- **Contract Drift Prevention:** Rust API DTOs generate OpenAPI 3.1 JSON via `utoipa`; CI runs `openapi-typescript` to generate `apps/web/src/api/schema.d.ts` and fails if uncommitted drift exists.
- **Error Schema:**
```json
{
  "error": {
    "code": "INSUFFICIENT_REPLICAS",
    "message": "The upload cannot satisfy replication factor 2.",
    "request_id": "0193a2b4-..."
  }
}
```

---

## 2. Endpoints

### Health & Auth
| Method | Path | Auth | Purpose | Failures |
|---|---|---|---|---|
| `GET` | `/health` | None | Liveness probe (`200 OK`) | — |
| `GET` | `/ready` | None | Readiness probe (DB, key, lock, reconciler complete) | `503` |
| `POST` | `/api/v1/auth/login` | None | Create browser session (returns CSRF token + sets cookie) or validate | `401`, `429` |
| `POST` | `/api/v1/auth/logout` | Admin | Invalidate current session | `401` |

### Cluster & Nodes
| Method | Path | Auth | Purpose | Idempotency |
|---|---|---|---|---|
| `GET` | `/api/v1/cluster` | Admin | Cluster settings, RF, health summary | Safe |
| `GET` | `/api/v1/cluster/capacity` | Admin | Detailed capacity & dedup accounting | Safe |
| `GET` | `/api/v1/nodes` | Admin | List registered nodes + health/capacity | Safe |
| `POST` | `/api/v1/nodes` | Admin | Enroll node (`name`, `endpoint_url`, `quota_bytes`, `node_token`, `failure_domain`) | Rejects duplicate name/URL (`409`) |
| `GET` | `/api/v1/nodes/{id}` | Admin | Inspect node details & replica count | `404` |
| `POST` | `/api/v1/nodes/{id}/drain` | Admin | Transition `operational_intent` → `DRAINING` | Idempotent |
| `POST` | `/api/v1/nodes/{id}/retire` | Admin | Retire node (`{ "confirm": true }`); blocks if sole replica exists | `409` if unsafe |

### Files, Transfers & Verification
| Method | Path | Auth | Purpose | Idempotency / Notes |
|---|---|---|---|---|
| `GET` | `/api/v1/files` | Admin | List/search/filter/sort `COMMITTED` files | Safe |
| `POST` | `/api/v1/files` | Admin | Streamed file upload (`Idempotency-Key` header, `X-File-Name`) | Idempotent per key; `409` duplicate name, `413` too large, `507` capacity |
| `GET` | `/api/v1/files/{id}` | Admin | Inspect file metadata, manifest chunks, and replica status | `404` |
| `PATCH` | `/api/v1/files/{id}` | Admin | Rename file metadata (`{ "name": "..." }`) | `409` if name taken |
| `DELETE` | `/api/v1/files/{id}` | Admin | Logical deletion (`state = DELETED`) | Idempotent |
| `GET` | `/api/v1/files/{id}/download` | Admin | Stream verified plaintext bytes (`X-MeshDrive-File-Digest` header) | Safe; aborts stream on error |
| `POST` | `/api/v1/files/{id}/verify` | Admin | Scrub & verify all chunks/replicas of a file | `404`, `503` |
| `GET` | `/api/v1/transfers` | Admin | List active & recent uploads | Safe |
| `GET` | `/api/v1/transfers/{id}` | Admin | Poll upload stage (`RECEIVING`, `REPLICATING`, `COMMITTED`, `FAILED`) | `404` |

### Replication, Repair, Events & Maintenance
| Method | Path | Auth | Purpose | Notes |
|---|---|---|---|---|
| `GET` | `/api/v1/replication` | Admin | Desired RF, under-replicated & unrecoverable chunk counts | Safe |
| `GET` | `/api/v1/repairs` | Admin | List repair jobs | Safe |
| `POST` | `/api/v1/repairs` | Admin | Trigger repair scan for under-replicated chunks | Idempotent |
| `GET` | `/api/v1/events` | Admin | Paginated operational event log | Safe |
| `POST` | `/api/v1/maintenance/gc/plan` | Admin | Dry-run GC preview (eligible generations + reclaimable bytes) | Safe |
| `POST` | `/api/v1/maintenance/gc/execute` | Admin | Execute physical GC (`{ "confirm": true, "plan_id": "..." }`) | Requires explicit confirmation |
