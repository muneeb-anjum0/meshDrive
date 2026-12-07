# Internal Storage-Node Protocol (`/internal/v1/`)

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Security & Transport Rules

- **Authentication:** Every `/internal/v1/*` request (except optional unauthenticated `/internal/v1/health` if isolated, though authenticated is preferred—**MVP:** all `/internal/v1/*` routes require `Authorization: Bearer <node_token>`).
- **SSRF & Redirect Protection:**
  - Only an authenticated admin can enroll node endpoints.
  - Coordinator validates `endpoint_url` scheme (`http://` on private/localhost dev, `https://` required for non-loopback LAN).
  - HTTP client **disables automatic redirects** (`Policy::none()`) so node credentials are never forwarded to unexpected hosts.
- **Request Limits & Timeouts:** Bounded connect timeout (e.g., 5s), per-chunk transfer timeout (e.g., 30s), max body size `4 MiB + 4 KiB` overhead.

---

## 2. Node Endpoints

| Method | Path | Purpose | Headers / Body | Responses |
|---|---|---|---|---|
| `GET` | `/internal/v1/health` | Liveness + protocol version | — | `200 OK` `{ "node_id", "protocol_version": 1, "status": "ok" }` |
| `GET` | `/internal/v1/capacity` | Disk & quota telemetry | — | `200 OK` `{ "quota_bytes", "physical_total_bytes", "physical_free_bytes", "managed_used_bytes" }` |
| `PUT` | `/internal/v1/chunks/{generation_id}` | Immutable atomic chunk write | `X-MeshDrive-Payload-Digest` (hex), `Content-Length`, raw envelope bytes | `201 Created` (new), `200 OK` (idempotent match), `409 Conflict` (digest mismatch or tombstoned), `507 Insufficient Storage` |
| `HEAD` | `/internal/v1/chunks/{generation_id}` | Check existence & digest (used for `UNCERTAIN` reconciliation) | — | `200 OK` (`X-MeshDrive-Payload-Digest`, `Content-Length`), `404 Not Found` |
| `GET` | `/internal/v1/chunks/{generation_id}` | Retrieve encrypted envelope | — | `200 OK` (raw bytes + `X-MeshDrive-Payload-Digest`), `404 Not Found` |
| `POST` | `/internal/v1/chunks/{generation_id}/verify` | Node reads local `.mchk` and recomputes BLAKE3 `PayloadDigest` | `{ "expected_payload_digest": "..." }` | `200 OK` `{ "valid": true/false, "actual_payload_digest": "..." }`, `404` |
| `DELETE` | `/internal/v1/chunks/{generation_id}` | Controlled physical deletion + tombstone | — | `200 OK` (deleted or already absent — idempotent) |
