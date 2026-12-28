# ADR 0019. Same-origin coordinator console

Accepted for Phase 9.1. Extends [ADR 0003](0003-shared-api-for-cli-and-ui.md) and [ADR 0018](0018-client.md).

## Decision

The optional Axum module in [api/web.rs](../../crates/meshdrive-coordinator/src/api/web.rs) serves trusted Vite output under `/console/` and a narrow session-authenticated API under `/browser/`. Both use the coordinator's HTTPS listener. Existing bearer requests to `/api/v1` work independently. The web module delegates to the same cluster, upload and download handlers. Only the coordinator decides whether an operation can proceed.

```mermaid
flowchart LR
  B[Browser] -->|TLS| W[Axum console and browser routes]
  W --> S[Process session table]
  W --> H[Coordinator handlers]
  C[SDK and CLI] -->|TLS and bearer| V[Versioned API]
  V --> H
  H --> M[Metadata and services]
  M -->|Encrypted generations| N[Storage nodes]
```

A separate backend for the frontend would add another secret holder, network hop and service lifecycle without an independent authority to delegate to. A browser using the long-lived admin bearer directly on every operation would complicate restoration and revocation. Keeping short-lived sessions beside the existing verifier avoids both costs. No extra runtime, database migration, cross-origin API or node protocol is required.

## Authentication and trust

Use one trusted hostname per cluster. Cookies apply across ports on a host. Do not share it with unrelated sites. Use separate browser profiles for multiple loopback labs. The coordinator, its operator-owned asset tree, private CA and administrator device are trusted. Never serve uploads, state directories or untrusted build output as application assets. A compromised same-origin script could act as the administrator even with HttpOnly cookies.

Login sends the administrator bearer once over TLS in the Authorization header. The form clears its input and the application stores no token in URLs, persistent browser storage, query keys, build configuration or logs. Decline password-manager prompts on shared devices. Axum uses the existing verifier and generates a fresh random UUID v4 session handle. The server returns a host-only `__Host-meshdrive` cookie with Secure, HttpOnly, SameSite=Strict and Path=/. The browser receives only remaining session milliseconds in JSON.

```mermaid
stateDiagram-v2
  [*] --> Anonymous
  Anonymous --> Anonymous: invalid token
  Anonymous --> Active: verified login
  Active --> Active: authenticated data request resets idle deadline
  Active --> Active: session probe leaves deadlines unchanged
  Active --> Anonymous: logout or restart
  Active --> Anonymous: idle or absolute expiry
```

All sessions belong to the one administrator. A bounded in-memory table suits this single process. No new credential protocol or persistent store is needed. A short mutex protects lease checks and is released before service work. At most 16 simultaneous sessions allow several devices without unbounded growth. Successful login replaces the presented session. At capacity a new device receives 503 until a slot frees. Expired rows are swept on login and validation. No background task is required.

Default idle expiry is 900 seconds to limit unattended access. Operators can set `idle_seconds` from 1 to 28800. Very short settings are for tests. An eight-hour absolute limit requires fresh sign-in after a working day. Monotonic deadlines expire at equality. Admission renews idle time, including explicit refresh. Probes, local navigation and focus alone do not. Already admitted transfers may finish. Logout removes the current entry and clears the cookie. Tabs share it. Other devices remain signed in. Restart discards all leases. Replace the admin credential and restart to invalidate all sessions. Browser close alone is not a revocation guarantee.

```mermaid
sequenceDiagram
  participant B as Console
  participant A as Axum middleware
  participant S as Session table
  participant H as Existing handler
  B->>A: Request with browser header and cookie
  A->>A: Check origin, request metadata and readiness
  A->>S: Validate lease
  alt Valid
    S-->>A: Admitted
    A->>H: Original request
    H-->>B: Coordinator response
  else Absent or expired
    A-->>B: 401
  end
```

Every browser API request requires `X-MeshDrive-Browser: 1`. Mutations require exact configured Origin. GET and HEAD allow an omitted Origin. Any supplied Origin must match. Fetch Metadata must say same-origin when supplied. No cross-origin preflight grant is provided. This uses the [OWASP custom-header pattern](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html) with strict cookies, rather than the early draft's synchronizer token. See [session guidance](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html) and [Axum middleware](https://docs.rs/axum/latest/axum/middleware/index.html).

Session requests accept no body. The upload handler retains streaming, admission, size and idle limits. Console responses disable caching, MIME sniffing and referrer transmission. Content policy restricts sources to self and disables framing, objects and base changes. Expiry requires login. Failed logout or interrupted mutations require checking current state before repeating. Coordinator downtime also prevents fresh application loads.

See [development and deployment](../development/web.md) and the [operation matrix](../api/browser.md).
