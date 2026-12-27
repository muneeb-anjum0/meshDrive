# Internal Storage-Node Protocol (`/internal/v1/`)

## Phase 7 implementation

Repair uses the same authenticated GET and immutable PUT paths, without a delete or overwrite path. See [recovery](../architecture/recovery-repair.md).

Secure nodes require TLS 1.3, a dedicated bearer verifier and the encrypted format. Physical checks cover the whole MDCH envelope. Only the coordinator checks the tag. See [secure operation](../security/secure-cluster.md).

Public GET /health and /ready expose service status. Under /internal/v1, authenticate GET /identity, /health and /capacity, PUT/HEAD/GET /chunks/{generation_id} and POST /chunks/{generation_id}/verify. PUT requires Content-Length and X-MeshDrive-Payload-Digest. Verification accepts expected_length and expected_digest. No DELETE handler is enabled.
Placement operations carry `X-MeshDrive-Node-Id`. Authenticated nodes reject a mismatched ID before dispatch. The coordinator requires the expected ID in the response and checks the BLAKE3 digest header and body on GET. PUT returns 201 with created=true or 200 with created=false. Unresolved acknowledgments never count as a confirmed placement.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Security & Transport Rules

- **Authentication & Credential Ownership:**
  - **Coordinator (Caller):** Must possess and send the actual outbound high-entropy 256-bit bearer token (`Authorization: Bearer <node_token>`), stored in a `0600` coordinator secrets store and redacted in all logs/`Debug` impls.
  - **Storage Node (Receiver):** Stores a **SHA-256 verifier** of the high-entropy random token (not a plaintext copy) and validates incoming tokens using constant-time comparison (`subtle::ConstantTimeEq`).
  - **Provisioning, Rotation & Revocation:** Tokens are generated securely at node enrollment; rotation updates the node's verifier (with optional dual-verifier window) then the coordinator's outbound secret; revocation removes the verifier on the node.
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
