# Browser integration matrix

## Pool observations

Phase 9.3 adds an optional `pool` to the existing cluster summary on both authenticated surfaces. Byte counters are `configured_bytes`, `reachable_bytes`, `eligible_bytes`, `observed_payload_bytes`, `allocatable_bytes` and `logical_bytes`. Counts include `eligible_domains` and `stale_nodes`. The [operator guide](../deployment/private-lan.md#capacity-and-placement) explains the population of each counter. Node summaries add `capacity_fresh` and nullable `reserved_bytes`. Per-node RESERVED charges are coordinator observations. Missing or stale observations cannot support an available-space claim. Cluster replication counters still distinguish reserved, writing, unsettled and uncertain charges. Reads across endpoints can observe different instants.

The [coordinator router](../../crates/meshdrive-coordinator/src/api.rs), [recovery routes](../../crates/meshdrive-coordinator/src/recovery_api.rs) and [protocol](../../crates/meshdrive-protocol/src) define the wire contract. This inventory supersedes illustrative Phase 0 URLs. Methods are explicit. Responses are JSON unless marked binary. See [wire details](client-api.md).

## Session surface

All rows require the [browser header and origin checks](../adr/0019-browser-console.md), with 403 for rejection, 405 for unsupported methods and 503 for unavailable service. Each route is same-origin. The server adds no cookie authorization to the bearer API.

| Operation | Method and path | Input and authority | Success | Other errors | Delivery |
| --- | --- | --- | --- | --- | --- |
| Login | POST /browser/session | Empty body, admin bearer | 200 remaining_ms and new cookie | 401, 413, 503 session limit | 9.1 form |
| Restore | GET /browser/session | Session cookie | 200 remaining_ms | 401 | 9.1 guard |
| Logout | DELETE /browser/session | Empty body, current cookie if present | 200 remaining_ms zero, clear cookie | 413 | 9.1 dialog |
| Overview | GET /browser/cluster | Session | 200 ClusterSummaryResponse | 401, 500 | 9.1 overview |
| Upload | POST /browser/files | Session and upload below | 201 or replay 200 FileMetadata | Same as upload plus 401 | 9.1 proof, 9.2 UI |
| Download | GET /browser/files/{id}/download | Session, file ID | 200 binary | Same as download plus 401 | 9.1 proof, 9.2 UI |

## Existing API

The first two paths are public and absolute. Prefix **every other path** with `/api/v1` and send the administrator bearer. Protected operations share 401 for failed authentication, 503 for unavailable service and 500 for internal or integrity errors. The error column lists additional relevant cases. Malformed inputs can also trigger framework rejections including 400, 415 or 422. For the console, use the same methods and suffixes with **`/browser` instead of `/api/v1`**, a session cookie and the browser checks above. For example, `PATCH /browser/files/{id}` renames a file. The two public paths stay absolute. Phase 9.2 adds listing, inspection, rename, logical deletion, verification, node administration, transfer history and recovery. The session routes remain separate. Job detail returns the job fields at the top level plus nullable source and destination IDs. Cursor lists request one extra record and advance after the last displayed ID.

| Operation | Method and path | Input | Success | Errors | Browser ownership |
| --- | --- | --- | --- | --- | --- |
| Liveness | GET /health | None | 200 HealthResponse | Transport failure | Public probe |
| Readiness | GET /ready | None | 200 ReadinessResponse | 503 | 9.1 restart test |
| Overview | GET /cluster | None | 200 ClusterSummaryResponse | Shared | 9.1 shared handler |
| List or search | GET /files | limit, offset, search | 200 FileListResponse | 400 | 9.2 |
| Upload | POST /files | Raw bytes and headers below | 201 new or 200 replay FileMetadata | 400, 408, 409, 413, 507 | 9.1 proof, 9.2 UI |
| Inspect | GET /files/{id} | File ID | 200 FileInspectResponse | 400, 404 | 9.2 |
| Download | GET /files/{id}/download | File ID | 200 octets, length, digest | 400, 404, stream interruption | 9.1 proof, 9.2 UI |
| Rename | PATCH /files/{id} | RenameFileRequest with name | 200 FileMetadata | 400, 404, 409 | 9.2 |
| Logical delete | DELETE /files/{id} | File ID | 200 FileMetadata | 400, 404, 409 | 9.2 |
| Verify | POST /files/{id}/verify | File ID | 200 VerifyFileResponse | 400, 404 | 9.2 |
| List uploads | GET /transfers | limit, offset | 200 TransferListResponse | 400 | 9.2 |
| Upload status | GET /transfers/{id} | Upload ID | 200 UploadStatus | 400, 404 | 9.2 |
| List nodes | GET /nodes | limit, offset | 200 NodeListResponse | 400 | 9.2 |
| Register | POST /nodes | EnrollNodeRequest | 201 NodeSummary | 400, 409 | 9.2 |
| Inspect node | GET /nodes/{id} | Node ID | 200 NodeSummary | 400, 404 | 9.2 |
| Start drain | POST /nodes/{id}/drain | Node ID | 200 Drain | 400, 404, 409 | 9.2 |
| Inspect drain | GET /nodes/{id}/drain | Node ID | 200 Drain | 400, 404, 409 | 9.2 |
| Cancel drain | DELETE /nodes/{id}/drain | Node ID | 200 Drain | 400, 404, 409 | 9.2 |
| Retire | POST /nodes/{id}/retire | Node ID | 200 Drain | 400, 404, 409 | 9.2 |
| List jobs | GET /repairs | after, limit, state | 200 Job array | 400, 409 | 9.2 |
| Inspect job | GET /repairs/{id} | Numeric job ID | 200 JobDetail | 400, 404, 409 | 9.2 |
| Observe orphans | GET /orphans | after, limit | 200 Candidate array | 400, 409 | 9.2 |
| Inspect protection | GET /generations/{id}/protection | Generation ID | 200 Report | 400, 404, 409 | 9.2 |
| Evaluate protection | POST /generations/{id}/protection | Generation ID | 200 Report | 400, 404, 409 | 9.2 |

Errors normally have an error object with code, message and request_id. Keep safe codes and status for diagnosis. Map 400/413/422 to input guidance, 401 to invalid login or lost session, 404 to missing resource, 409 to a refresh requirement, 507 to insufficient placement or capacity, and 503 to unavailability. Unexpected success bodies fail validation. A lost or ambiguous mutation response requires reconciliation.

## Transfer contract and presentation

Send one `X-File-Name` for visible ASCII or `X-File-Name-Hex` for hex-encoded UTF-8, at most 255 decoded bytes. Use a File as the body and set `X-Expected-Size` from File.size. The browser controls Content-Length. Expected size and `X-Expected-Digest` are optional. The latter is 64 lowercase BLAKE3 hex characters. Optional replication_factor, X-Replication-Factor and X-MeshDrive-Replication-Factor must agree. Idempotency-Key is optional, nonempty and at most 128 bytes. Do not generate new keys or replay automatically on uncertainty.

```mermaid
stateDiagram-v2
  [*] --> Preparing
  Preparing --> CancelledLocally: abort before dispatch
  Preparing --> Transferring: send File
  Transferring --> AwaitingAcknowledgement: body sent
  Transferring --> Uncertain: abort after dispatch
  AwaitingAcknowledgement --> Committed: matching committed FileMetadata
  AwaitingAcknowledgement --> Failed: definite rejection
  AwaitingAcknowledgement --> Uncertain: response lost
  Uncertain --> Committed: authoritative reconciliation
```

A sent body proves no commit. Check returned identity, size, state and any expected digest. Reconcile ambiguous results with file and transfer records. No percentage is appropriate without measured progress. The console sends a hex name, expected size and optional RF. It checks committed state, ID format, name, size and minimum requested copies. It does not supply a digest or idempotency key. The upload response lacks an upload ID, so matching a name alone is inconclusive.

```mermaid
flowchart TD
  Request[Authenticated fetch] --> Headers[Check length and digest headers]
  Headers --> Stream[Consume octet stream]
  Stream -->|Truncation or abort| Incomplete[Failed or cancelled locally]
  Stream -->|Full length| Complete[Transfer completed]
  Complete -->|Independent matching digest| Verified[Integrity verified]
  Complete --> Managed[Browser save outcome may be unknown]
```

The coordinator checks physical payloads, authenticated content and plaintext integrity. A failure can interrupt a 200 stream. Check Content-Length and X-MeshDrive-File-Digest against metadata. A matching header alone does not independently verify bytes. The console independently computes BLAKE3 incrementally and compares it to metadata before requesting a save. It buffers at most 64 MiB of payload per download for a Blob. Browser copies may add memory overhead. Treat output as data. The browser header requires fetch, so a direct navigation cannot download. Use the CLI or SDK above the browser limit. A save prompt cannot establish atomic no-clobber publication or directory sync. Cancellation stops local consumption only. No cross-browser file-system guarantee is claimed.
