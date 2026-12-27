# Coordinator coverage

Only the first two routes are public. Prefix the remainder with /api/v1 and authenticate with the administrator bearer. Success is JSON 200 unless indicated. Protected calls may return 401, validation 400/422, missing resources 404, conflicts 409, size limits 413 and availability failures 503. See the [wire contract](../api/client-api.md) for error codes. Baseline coverage refers to coordinator api_and_files (F), distributed_cluster (D) and deploy/demo.py (R). New client paths run through demo.py --cli and adversarial transport tests.

|Method and route|Input → response|SDK → command|Baseline / gap|
|---|---|---|---|
|GET /health|none → HealthResponse|connect → doctor|R|
|GET /ready|none → ReadinessResponse or 503|connect → doctor|R|
|GET /files|limit, offset, search → FileListResponse|files → ls, search|F|
|POST /files|binary + name, size, digest, optional RF → FileMetadata 201 or replay 200|upload → upload|F/D, extend ASCII name for UTF-8|
|GET /files/{id}|none → FileInspectResponse|inspect → inspect|F|
|GET /files/{id}/download|none → octets, length and digest|download → download|F/D|
|POST /files/{id}/verify|none → VerifyFileResponse|verify → verify|F/D|
|PATCH /files/{id}|RenameFileRequest → FileMetadata|rename → rename|F|
|DELETE /files/{id}|none → FileMetadata|delete → rm|F|
|GET /transfers|limit, offset → TransferListResponse|transfers → transfers list|F|
|GET /transfers/{id}|none → UploadStatus|transfer → transfers inspect|F|
|GET /cluster|none → ClusterSummaryResponse|cluster → status, login, doctor|R|
|GET /nodes|limit, offset → NodeListResponse|nodes → nodes list|R|
|POST /nodes|EnrollNodeRequest → NodeSummary 201|register → nodes register|D/R|
|GET /nodes/{id}|none → NodeSummary|node → nodes inspect|D|
|POST /nodes/{id}/drain|none → Drain|start_drain → nodes drain|R|
|GET /nodes/{id}/drain|none → Drain|drain_status → nodes drain-status|R, extend blocked counts|
|DELETE /nodes/{id}/drain|none → Drain|cancel_drain → nodes cancel-drain|Phase 7 handler|
|POST /nodes/{id}/retire|none → Drain|retire → nodes retire|R|
|GET /repairs|after, limit, state → Job array|repairs → repairs list|R|
|GET /repairs/{id}|none → Job with latest attempt nodes|repair → repairs inspect|new authenticated lookup|
|GET /orphans|after, limit → Candidate array|orphans → repairs orphans|R, observation only|
|GET /generations/{id}/protection|none → Report|protection → repairs protection|R|
|POST /generations/{id}/protection|none → Report|evaluate → repairs evaluate|R|

No node transport endpoints are client operations. Local configuration, completions and logout have no coordinator side effects.
