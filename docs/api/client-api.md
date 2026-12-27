# Client REST API Specification (`/api/v1/`)

## Phase 8 wire additions

See the [complete method map](../cli/api.md). Use one upload filename header. Existing `X-File-Name` accepts visible ASCII. `X-File-Name-Hex` accepts up to 510 ASCII hex digits encoding a UTF-8 logical filename. Invalid encoding, duplicate names and invalid components fail validation. The CLI also sends expected size, expected digest and optional `X-Replication-Factor`. New commits return 201. The client does not generate idempotency keys.

Authenticated `GET /api/v1/repairs/{id}` returns one job with nullable `source` and `destination` node IDs from its latest recorded attempt and reservation, or 404. All drain responses add `affected`, `blocked` and `capacity_blocked` counts for referenced generations confirmed on that node. They describe current observations. The existing retirement transaction still requires draining intent, no remaining dependencies and no outstanding unresolved writes. No metadata migration is needed.

The SDK checks protocol 1 and the secure payload format. It ignores additive JSON fields, rejects malformed required fields and caps JSON success bodies at 4 MiB and structured errors at 16 KiB. Authorization and missing-resource errors can be classified by status without reading a body. Old deployments may lack job detail, drain counters or UTF-8 headers. Upgrade the coordinator for the full command set.

## Phase 7 recovery API

All paths below are relative to `/api/v1` and require the admin bearer over HTTPS. Development clusters reject maintenance operations. Responses contain observations and can change between requests. Job times are Unix seconds. GET lists return JSON arrays. Use the last job_id or cursor as the next `after` value. The default limit is 32, maximum 100.

| Method and path | Meaning |
|---|---|
| `GET /repairs?state=BLOCKED&after=0&limit=32` | Filter by optional uppercase state. Inspect job_id, generation_id, priority, reason, state, attempts, created, due, finished and safe last_error. |
| `GET /generations/{id}/protection` | Inspect live RF, historical receipts, structural owners, available, verified, readable, bad, invalid, unknown, prolonged and draining counts. blocked indicates an open blocked job. |
| `POST /generations/{id}/protection` | Re-evaluate recorded evidence and prioritize that generation for the next scrub. Returns current observations. |
| `GET /nodes/{id}/drain` | Intent, remaining dependencies, outstanding writes and safe_to_retire. Interpret safety only for DRAINING nodes. |
| `POST /nodes/{id}/drain` | Move ACTIVE to DRAINING. Reads continue. |
| `DELETE /nodes/{id}/drain` | Cancel a drain and restore ACTIVE intent. |
| `POST /nodes/{id}/retire` | Recheck the drain and change to RETIRED. Invalid or unsafe transitions return 409. |
| `GET /orphans?after=0&limit=32` | Page through recorded placement classifications. No deletion authority or filesystem listing. |

Generation health is UNREFERENCED, PROTECTED, READABLE_DEGRADED, NO_INTACT_RECORDED_SOURCE, UNAVAILABLE or NO_VERIFIED_SOURCE. The no-intact-source classification concerns observed recorded copies only. A missing object can reappear. The coordinator cannot establish permanent loss of offline media. The cluster response adds `recovery` with pending, running, retry_wait, blocked, completed, draining, degraded, excess, reserved_bytes, last_scrub and checked. Excess counts generations with more currently verified active copies than required. See [recovery semantics](../architecture/recovery-repair.md).

## File and cluster API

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
