# Storage Format & Canonical Chunk Encryption

The [Phase 6 wire contract](../security/secure-cluster.md) governs secure writes. The original design below uses the default 4 MiB size for examples.

## 1. Identity Hierarchy & Exact Representations

MeshDrive strictly separates five distinct concepts that must never be conflated:

1. **Plaintext Content Identity (`PlaintextDigest`):** 32-byte BLAKE3 hash of raw plaintext chunk bytes (0..4 MiB). Used for deduplication lookup and end-to-end plaintext verification on download.
2. **Canonical Logical Chunk (`ChunkId`):** `UUIDv4` identifying the logical metadata record in SQLite. **Never** interchangeable with `PlaintextDigest`.
3. **Physical Chunk Generation (`ChunkGenerationId`):** `UUIDv4` identifying a specific, immutable encrypted instantiation of a `ChunkId`.
4. **Encrypted Payload Identity (`PayloadDigest`):** 32-byte BLAKE3 hash of the entire serialized encrypted envelope. Used by storage nodes for local integrity scrubbing without needing the decryption key.
5. **Replica Identity (`(ChunkGenerationId, NodeId)`):** A physical copy of a specific generation stored on a specific node.

| Type | Internal Rust | SQLite Encoding | JSON / CLI Encoding | Filesystem / AAD |
|---|---|---|---|---|
| `FileId`, `UploadId`, `NodeId`, `ChunkId`, `ChunkGenerationId` | Distinct `Uuid` (UUIDv4) newtypes | Lowercase hyphenated `TEXT` | Lowercase hyphenated UUID string (strictly validated) | `ChunkGenerationId`: `<2-hex>/<uuid>.mchk`; AAD: 16-byte raw `ChunkId` + `ChunkGenerationId` |
| `PlaintextDigest`, `PayloadDigest` | Distinct `[u8; 32]` newtypes | 64-char lowercase hex `TEXT` | 64-char lowercase hex string (rejects wrong len/case/chars) | AAD: 32-byte raw `PlaintextDigest` |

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
| `8` | `24` bytes | `nonce` | 192-bit CSPRNG nonce (`getrandom::fill`) |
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
- **Nonce Safety:** Every new encryption operation (creating a new `ChunkGeneration`) MUST draw a fresh 24-byte nonce from `getrandom::fill`. Copying an already-encrypted canonical envelope to another node for replication/repair reuses the existing envelope bytes and does **not** re-encrypt.
- **Key Storage:** 256-bit master key stored outside the Git repo (e.g., `/etc/meshdrive/master.key` with `0600` permissions or injected via secret file in Docker). Never logged, never sent to nodes, never exposed in the Web UI.
- **Security Honesty:**
  - The coordinator is trusted and processes plaintext.
  - MeshDrive provides **encryption at rest on storage nodes**, not zero-knowledge or end-to-end encryption.
  - Storing `PlaintextDigest` in SQLite reveals chunk-level equality across files if the coordinator DB is compromised.

---

## 4. Storage Node Local Persistence Layout

Each storage node stores only opaque encrypted envelopes under `<storage_root>/`:
- **Active chunks:** `<storage_root>/chunks/<first_2_hex_of_gen_id>/<generation_id>.mchk`
- **Staging temp files:** `<storage_root>/tmp/ with a random tempfile name` (same filesystem as `chunks/` so `hard_link` is atomic).
- **Atomic No-Replace Publication Protocol (Safe Rust):**
  1. Verify node quota allows `content_length` bytes.
  2. Stream body to `tmp/<generation_id>.<request_id>.tmp` while computing BLAKE3 (`PayloadDigest`) and enforcing `content_length`.
  3. Verify computed `PayloadDigest` matches `X-MeshDrive-Payload-Digest` header.
  4. Call `sync_all()` on the temp file.
  5. **Atomic no-clobber publish via `std::fs::hard_link(&tmp_path, &dest_path)`** on the same filesystem (`link(2)` fails atomically with `AlreadyExists` if `dest_path` already exists, never overwriting it, and requires zero `unsafe` code).
  6. If `hard_link` returns `AlreadyExists`: open the existing `dest_path`, compute its `PayloadDigest`, sync the existing file and shard directory (ensuring durability even under concurrent creation), and remove `tmp_path` (never touching `dest_path`). Return `200 OK` if digests match (idempotent), or `409 Conflict` if they differ.
  7. On successful `hard_link`: call `sync_all()` on the destination parent directory (and `data_dir` if the shard directory was newly created) and remove `tmp_path`.
- **Durability Distinction:** File + directory `sync_all()` protects against process crashes; power-loss durability additionally depends on the underlying Linux filesystem and storage hardware honoring flush barriers.
- **Verification (Phase 2):** Concurrent conflicting `PUT`s for the same `ChunkGenerationId` with different payloads yield exactly one `Created` and `ConflictingPayload` for all others without corrupting the published file.

## 5. Phase 2 Development Payload Namespace (`MDDEV01\0`)

Explicit development mode retains a strictly separate development namespace (`StorageNamespace::Development`):
- **Path:** `<storage_root>/payloads/<2-hex>/<generation_id>.devchunk`
- **Binary Header:** `MDDEV01\0` (8 bytes) + `plaintext_len` (`u64` LE, 8 bytes) + raw plaintext bytes.
- **Safety:** Production `MDCH` readers reject `MDDEV01\0`, and development payloads are never suitable for sensitive user data. Secure remote mode uses `StorageNamespace::Production` (`chunks/*.mchk`) and `MDCH` v1 authenticated encryption.
