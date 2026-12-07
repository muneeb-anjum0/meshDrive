# Storage Format & Canonical Chunk Encryption

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Identity Hierarchy

MeshDrive strictly separates five distinct concepts that must never be conflated:

1. **Plaintext Content Identity (`PlaintextDigest`):** 32-byte BLAKE3 hash of raw plaintext chunk bytes (0..4 MiB). Used for deduplication lookup and end-to-end plaintext verification on download.
2. **Canonical Logical Chunk (`ChunkId`):** Metadata record uniquely keyed by `PlaintextDigest`.
3. **Physical Chunk Generation (`ChunkGenerationId`):** A specific, immutable encrypted instantiation of a `ChunkId`. If a chunk is deleted and later re-uploaded, it receives a **new** `ChunkGenerationId` so stale delete requests targeting an older generation cannot delete newly uploaded data.
4. **Encrypted Payload Identity (`PayloadDigest`):** 32-byte BLAKE3 hash of the entire serialized encrypted envelope. Stored in coordinator metadata and used by storage nodes for local integrity scrubbing without needing the decryption key.
5. **Replica Identity (`(ChunkGenerationId, NodeId)`):** A physical copy of a specific generation stored on a specific node.

```text
Plaintext Bytes (<= 4 MiB)
   │
   ├─► BLAKE3 ──► PlaintextDigest (dedup key + download plaintext check)
   │
   ▼
Canonical Chunk (ChunkId)
   │
   ▼
Physical Generation (ChunkGenerationId = UUIDv4)
   │
   ▼
XChaCha20-Poly1305 Seal (Key, Random 24B Nonce, AAD)
   │
   ▼
Encrypted Envelope Bytes
   │
   ├─► BLAKE3 ──► PayloadDigest (node-level integrity check)
   │
   ├──► Replica on Node A  (path: <root>/chunks/<prefix>/<generation_id>.mchk)
   └──► Replica on Node B  (path: <root>/chunks/<prefix>/<generation_id>.mchk)
```

---

## 2. Versioned Encrypted Chunk Envelope (v1)

All multi-byte integers are **little-endian**.

| Offset | Size | Field | Description |
|---|---|---|---|
| `0` | `4` bytes | `magic` | ASCII `"MDCH"` (`0x4D, 0x44, 0x43, 0x48`) |
| `4` | `2` bytes | `version` | `u16` = `1` |
| `6` | `2` bytes | `algorithm_id` | `u16` = `1` (`XChaCha20-Poly1305`) |
| `8` | `24` bytes | `nonce` | 192-bit CSPRNG nonce (`OsRng`) |
| `32` | `4` bytes | `plaintext_len` | `u32` (must be `1..=max_chunk_size`) |
| `36` | `N` bytes | `ciphertext` | Encrypted plaintext (`N = plaintext_len`) |
| `36 + N` | `16` bytes | `tag` | Poly1305 authentication tag |

- **Total Envelope Size:** `52 + plaintext_len` bytes (max `4,194,356` bytes for a 4 MiB chunk).
- **Associated Authenticated Data (AAD):** `magic || version || algorithm_id || chunk_id (16B) || generation_id (16B) || plaintext_digest (32B) || plaintext_len (4B)`.
  - Binding `generation_id` and `plaintext_digest` in AAD prevents an attacker or buggy node from swapping envelopes between generations or chunks.
- **Invalid Format Rejection:** Any file smaller than `52` bytes, with unknown `magic`/`version`/`algorithm_id`, or `ciphertext_len != plaintext_len + 16` is rejected immediately before decryption.

---

## 3. Cryptographic & Key Management Rules

- **Library:** `chacha20poly1305` (`XChaCha20Poly1305`) + `zeroize` for wrapping the 32-byte master key in memory.
- **Nonce Safety:** Every new encryption operation (creating a new `ChunkGeneration`) MUST draw a fresh 24-byte nonce from `OsRng`. Copying an already-encrypted canonical envelope to another node for replication/repair reuses the existing envelope bytes and does **not** re-encrypt.
- **Key Storage:** 256-bit master key stored outside the Git repo (e.g., `/etc/meshdrive/master.key` with `0600` permissions or injected via secret file in Docker). Never logged, never sent to nodes, never exposed in the Web UI.
- **Security Honesty:**
  - The coordinator is trusted and processes plaintext.
  - MeshDrive provides **encryption at rest on storage nodes**, not zero-knowledge or end-to-end encryption.
  - Storing `PlaintextDigest` in SQLite reveals chunk-level equality across files if the coordinator DB is compromised.

---

## 4. Storage Node Local Persistence Layout

Each storage node stores only opaque encrypted envelopes under `<storage_root>/`:
- **Active chunks:** `<storage_root>/chunks/<first_2_hex_of_gen_id>/<generation_id>.mchk`
- **Staging temp files:** `<storage_root>/tmp/<generation_id>.<request_id>.tmp` (same filesystem as `chunks/` so `rename` is atomic).
- **Atomic Write Protocol:**
  1. Verify node quota allows `content_length` bytes.
  2. Stream body to `tmp/` while computing BLAKE3 (`PayloadDigest`) and enforcing `content_length`.
  3. Verify computed `PayloadDigest` matches `X-MeshDrive-Payload-Digest` header.
  4. `sync_all()` on the temp file.
  5. If `<generation_id>.mchk` already exists: compare its `PayloadDigest`—return `200 OK` (idempotent) if identical, or `409 Conflict` if different (never overwrite).
  6. Atomically `rename` temp file to `chunks/.../<generation_id>.mchk` and `sync_all()` parent directory.
