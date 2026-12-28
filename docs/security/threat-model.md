# Security Architecture & Threat Model

## Phase 9 browser boundary

The console can submit administrative writes, including retirement. The coordinator checks session validity and applies the same state transitions as the CLI. Confirmations help prevent operator mistakes. They confer no permissions. A credential reference identifies a pre-provisioned coordinator file. Keep private material outside the static root and outside form fields. Treat metadata and messages as untrusted text.

A request may finish after a disconnect, expiry or local cancellation. Inspect durable records before repeating it. Browser memory can contain plaintext until released. Only offer a download after validating length and digest, and use the CLI when durable publication matters. Protect screenshots and downloads as operational data. The following scope assumes a trusted coordinator and trusted application assets.


[ADR 0019](../adr/0019-browser-console.md) supersedes the draft browser authentication design below. Enable the console only on a trusted dedicated HTTPS host. The administrator, browser profile, trusted CA and deployed assets are in scope for credential protection. Same-origin scripts can issue privileged requests. HttpOnly limits script access to the cookie but cannot protect a compromised console. Use trusted builds, strict origin checks, a required custom header, no CORS grants and text-only metadata rendering. Close shared sessions explicitly. Restart after rotating the administrator credential. The bearer API ignores browser cookies. No browser access to node credentials, encryption keys, SQLite or internal APIs is required.

The overview is a snapshot. Disconnects can leave operations uncertain. Follow the [transfer and request rules](../api/browser.md). Future browser controls, including broader operational abuse controls, must be evaluated separately.

## Phase 7 implementation

A storage node may lie about publication. Repair checks the receipt and authenticates a full readback. This still cannot prove future retention. See [recovery](../architecture/recovery-repair.md).

Trust the coordinator, its host, metadata and private CA. Assume nodes may read, replay, modify or lose their stored bytes. Treat network traffic as hostile. Only explicit development clusters use HTTP. See [secure operation](../security/secure-cluster.md).

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Authentication & Transport Boundaries

- **Single-Administrator Model:** One admin credential/identity governs `/api/v1/`.
  - **CLI:** Reads token from `~/.config/meshdrive/credentials.toml` (`0600` permissions) or `MESHDRIVE_TOKEN` env var (never CLI flags, avoiding `ps` leakage).
  - **Web UI:** Same-origin `HttpOnly; SameSite=Strict` secure cookie, required browser header and origin checks. The coordinator serves the development build over HTTPS.
  - **Storage Nodes:** Distinct per-node bearer tokens stored hashed (e.g., Argon2id or SHA-256 of high-entropy 256-bit random token) on the node and coordinator.
- **Network Transport:** Coordinator binds `127.0.0.1` by default. Multi-machine LAN deployments require TLS (reverse proxy or native `rustls`) for both `/api/v1/` and `/internal/v1/`.
- **Secret Redaction:** `tracing` layers and `Debug` impls redact tokens, cookies, and keys (`[REDACTED]`).

---

## 2. Structured Threat Model

| Threat | Asset | Trust Boundary | Impact | Mitigation | Residual Risk / Verification |
|---|---|---|---|---|---|
| **Unauthorized API Access** | Files, cluster control | Client ↔ Coordinator | Data theft/destruction | Bearer token / `HttpOnly` session + login rate-limit | Single-admin compromise = full access; Phase 11 auth tests |
| **Malicious / Path-Traversal Input** | Host filesystem | Client ↔ Coordinator | Arbitrary file read/write | Strict filename validation; physical paths use `generation_id` UUIDs only | Phase 11 security tests |
| **Compromised Storage Node** | Encrypted chunks | Coordinator ↔ Node | Tampering, lying about capacity | AEAD + `PayloadDigest` + `PlaintextDigest` verify on read; node has no key | Node can withhold/delete its own replicas (mitigated by `RF=2`); Phase 11 |
| **Compromised Coordinator** | Keys, SQLite, plaintext | Trusted core | **Full system compromise** | **Explicitly out of scope (trusted in MVP)** | Documented MVP limitation |
| **Network Interception** | Tokens, plaintext in transit | Client/Node ↔ Coord | Eavesdropping / MITM | TLS required for LAN; localhost default | Misconfigured plain HTTP on LAN; Phase 13 docs |
| **Payload Tampering** | Stored `.mchk` files | Node disk | Silent data corruption | BLAKE3 `PayloadDigest` + XChaCha20-Poly1305 tag + AAD | Phase 6 & 11 fault injection |
| **Credential / Backup Theft** | `master.key`, SQLite DB | Host filesystem | Offline decryption / metadata leak | `0600` file permissions; keys excluded from Git & UI | Host root compromise; Phase 10 backup docs |
| **Metadata Plaintext-Hash Leak** | `chunks.plaintext_digest` | Coordinator DB | Reveals chunk equality across files | Acknowledged in §13; DB protected by host OS permissions | Inherent to cluster-wide dedup |
| **Symlink Abuse on Node** | Host filesystem | Node ↔ Local disk | Escape from storage root | Dedicated root, UUID filenames, `O_NOFOLLOW` / canonicalize check | Phase 11 security tests |
| **Storage / Resource Exhaustion** | Disk, RAM, FDs | Client ↔ Coord ↔ Node | DoS / ENOSPC | Body limits, 4 MiB streaming, semaphores, reservations, node quota `507` | Phase 11 & 12 stress tests |
| **Replay / Duplicate Upload** | File state | Client ↔ Coordinator | Duplicate files | `Idempotency-Key` + unique active filenames | Phase 3 & 5 tests |
| **SSRF via Node Enrollment** | Internal LAN services | Admin → Coord → Network | Probing internal endpoints | Admin-only enrollment, URL validation, HTTP redirects disabled | Phase 4 & 11 tests |
| **CSRF / XSS** | Browser session | Browser ↔ Web UI | Unauthorized actions | Secure HttpOnly Strict cookie, custom header, exact mutation origin, React escaping and CSP | Phase 9 & 11 tests |
| **Unsafe GC / Maintenance** | Chunk generations | Admin → Coord → Node | Accidental data loss | Dry-run plan, `--confirm`, `DELETING` tombstone, `ChunkGenerationId` | Phase 7 & 11 tests |
| **Encryption Key Loss** | `master.key` | Host operations | Permanent data loss | Explicit backup/restore procedures & warnings | Operational discipline (MVP limitation) |
