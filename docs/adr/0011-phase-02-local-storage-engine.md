# ADR-0011: Phase 2 Local Storage Engine & Development Payload Format

- **Status:** Accepted
- **Context:** Phase 2 implements local chunking, BLAKE3 hashing, manifest validation, immutable payload persistence, and reconstruction before SQLite metadata (Phase 3) and XChaCha20-Poly1305 encryption (Phase 6) exist.
- **Decision:**
  1. **Development Namespace (`MDDEV01\0`):** Store Phase 2 unencrypted payloads under `payloads/<2-hex>/<generation_id>.devchunk` with an explicit 16-byte `MDDEV01\0` + `plaintext_len` header, completely separate from production `chunks/*.mchk` (`MDCH` v1).
  2. **Verified Single-Pass Reads:** `LocalPayloadStore::get_verified` reads bounded payloads into memory and verifies length + `PayloadDigest` before returning bytes, avoiding verify-then-reopen TOCTOU races.
  3. **Deserialization Validation:** `FileManifest` implements custom `Deserialize` delegating to `FileManifest::from_parts` so deserialized manifests cannot bypass index, offset, length, or SQLite `i64` invariants.
  4. **Session-Scoped Dedup:** `DevDeduplicationIndex` is an explicit in-memory `HashMap` capped at `100,000` entries that always calls `store.verify(...)` on a hit before reusing a physical generation.
- **Consequences:** Phase 2 payloads are unencrypted and deduplication is non-persistent across restarts; Phase 6 replaces `MDDEV01\0` with `MDCH` v1 without changing `LocalPayloadStore`'s opaque `hard_link` persistence contract.
