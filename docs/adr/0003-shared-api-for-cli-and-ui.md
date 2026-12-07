# ADR-0003: Shared Versioned API, OpenAPI Typegen, and Auth Boundaries

- **Status:** Accepted
- **Context:** Both the Rust CLI and React Web UI must expose identical storage and cluster capabilities without drifting or duplicating business logic.
- **Decision:** Expose one versioned REST API (`/api/v1/`) from the coordinator. Generate OpenAPI 3.1 from Rust DTOs (`utoipa`) and TypeScript types via `openapi-typescript`. Authenticate CLI via Bearer tokens (`0600` config file / env var) and Browser via same-origin `HttpOnly; SameSite=Lax` cookies + `X-CSRF-Token`.
- **Alternatives:** Separate GraphQL/gRPC for UI vs CLI, or storing JWTs in browser `localStorage`.
- **Rationale:** Single REST surface guarantees feature parity; `HttpOnly` + CSRF protects browser sessions against XSS token theft; OpenAPI typegen catches schema drift in CI.
- **Consequences:** Requires Vite dev proxy (`/api` -> coordinator) during local frontend development; adds `utoipa` derive macros to API DTOs.
- **Risks:** Macro verbosity; mitigated by keeping DTOs flat in `meshdrive-protocol`.
- **Reconsideration:** Re-evaluate if multi-user RBAC or OAuth2/OIDC is added post-MVP.
