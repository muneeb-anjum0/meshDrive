# ADR-0007: HTTP-Based Internal Node Protocol

- **Status:** Accepted
- **Context:** Coordinator and storage nodes need a simple, debuggable, firewall-friendly protocol for health, capacity, and chunk transfer.
- **Decision:** Use HTTP/1.1+REST (`/internal/v1/`) over `reqwest` (`rustls-tls`) with per-node bearer tokens, `Policy::none()` redirect disabling, explicit timeouts, and `PayloadDigest` headers.
- **Alternatives:** gRPC (`tonic`), raw TCP framing, or S3-compatible protocol.
- **Rationale:** Reuses Axum/Reqwest already in the stack, avoids protobuf build complexity, and keeps node operations inspectable with standard tools.
- **Consequences:** Slightly higher header overhead per 4 MiB chunk (negligible relative to 4 MiB payload).
- **Risks:** SSRF if untrusted users could enroll node URLs; mitigated by admin-only enrollment, URL validation, and disabled redirects.
- **Reconsideration:** Re-evaluate only if profiling in Phase 12 shows HTTP framing is a measurable bottleneck.
