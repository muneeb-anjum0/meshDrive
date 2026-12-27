# ADR 0018. Secure Rust client and CLI

Accepted for Phase 8.

## Context

Shell users and Rust callers need the same secure operations. The coordinator owns metadata, content checks, keys, reservations and recovery. Exposing node APIs to client code would split those responsibilities.

## Decision

Keep terminal I/O, local profiles and confirmation in meshdrive-cli. Keep authenticated operations and transfer verification in meshdrive-client. Share wire contracts via meshdrive-protocol. Its optional SQLx derives are enabled by the coordinator. The standalone client graph has no SQLx. Add UTF-8 upload names, a bounded single-job lookup and drain counters without schema changes.

The CLI adds Clap 4.6.10 for parsing, clap_complete 4.6.12 for static shell generation and rpassword 7.5.5 for hidden input. Clap uses derive, std, help, usage and error-context. Existing workspace dependencies provide serialization, streaming, hashing, private I/O and TLS. The SDK uses Reqwest 0.12.28 with Rustls, Tokio file and I/O utilities, futures-util, thiserror, Serde, serde_json, tempfile, rustix, BLAKE3 and the shared crates. The CLI reuses TOML, Serde, serde_json, Tokio, tempfile, rustix, zeroize and BLAKE3. No terminal framework or second TLS provider is needed.

## Consequences

The two-pass upload binds the coordinator commit to locally measured data at the cost of an extra source read. Downloads require local staging space, directory synchronization and Linux procfs. Profile files rely on account isolation. The client can report uncertainty after interruption. Only the coordinator can establish remote state. See [flows](../architecture/client.md) and [contracts](../cli/api.md).
