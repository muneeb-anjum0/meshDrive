# ADR-0006: Authenticated Chunk Encryption (XChaCha20-Poly1305)

- **Status:** Accepted
- **Context:** Storage nodes may reside on untrusted disks or separate machines and must not access plaintext user data.
- **Decision:** Encrypt each new `ChunkGeneration` on the coordinator using `XChaCha20-Poly1305` (`chacha20poly1305` crate) with a 256-bit master key (`zeroize`-wrapped), a 24-byte `OsRng` nonce, and a versioned v1 binary envelope (`magic || version || alg || nonce || len || ciphertext || tag`) with AAD binding `chunk_id`, `generation_id`, `plaintext_digest`, and `plaintext_len`.
- **Alternatives:** AES-256-GCM (96-bit nonce requires careful counter management to avoid collision with random nonces), or client-side E2EE (incompatible with coordinator-side dedup in MVP).
- **Rationale:** 192-bit XChaCha20 nonces are safe for random generation; Poly1305 + AAD detects any tampering or chunk-swapping; reusing canonical envelopes for dedup avoids re-encrypting identical data.
- **Consequences:** Coordinator is trusted with plaintext; `PlaintextDigest` in SQLite leaks chunk equality; key rotation is deferred to post-MVP.
- **Risks:** Loss of `master.key` causes permanent data loss.
- **Reconsideration:** Add key IDs in envelope header (supported by versioning) if key rotation is added post-MVP.
