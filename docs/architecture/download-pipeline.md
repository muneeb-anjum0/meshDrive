# Download Pipeline

## Phase 8 implementation

The [client](client.md) independently checks length and digest before syncing and publishing a private staging file.

## Phase 7 implementation

Reads can use draining owners and exclude retired identities. A failed integrity check can trigger independent background repair. See [recovery](../architecture/recovery-repair.md).

An invalid tag excludes that replica. The next recorded owner may still supply the chunk. See [secure operation](../security/secure-cluster.md).

Read the ordered manifest through the selected PayloadTransport. Try fresh healthy owners first within each integrity tier, then other recorded owners. A failed attempt discards its complete buffer. Exhaustion ends the stream. Discard partial files even if the initial HTTP status indicated success.

```mermaid
flowchart TD
    Manifest --> Next{Another recorded owner?}
    Next -->|Yes| GET[Fetch a complete bounded response]
    GET --> Valid{Owner, length and digest valid?}
    Valid -->|No| Next
    Valid -->|Yes| Decode{AEAD and plaintext valid?}
    Decode -->|No| Next
    Decode -->|Yes| Last{Last chunk?}
    Last -->|No| Stream[Send verified chunk]
    Stream --> Next
    Last -->|Yes| Whole{File size and digest valid?}
    Whole -->|Yes| Finish[Release final frame]
    Whole -->|No| Fail[Abort transfer]
    Next -->|No| Fail
```

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Future design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Download Sequence

```mermaid
sequenceDiagram
    autonumber
    actor Client as CLI / Browser
    participant Coord as Coordinator
    participant DB as SQLite Metadata
    participant Node1 as Storage Node A
    participant Node2 as Storage Node B

    Client->>Coord: GET /api/v1/files/{file_id}/download
    Coord->>DB: Lookup COMMITTED file + ordered file_chunks
    Coord->>Coord: Pin active generation_ids in memory (GC protection)
    Coord-->>Client: 200 OK (Content-Length, X-MeshDrive-File-Digest, stream)
    loop For each manifest entry in chunk_index order
        Coord->>DB: Select CONFIRMED replicas on HEALTHY nodes
        Coord->>Node1: GET /internal/v1/chunks/{gen_id}
        alt Node1 unreachable or PayloadDigest/AEAD/PlaintextDigest fails
            Coord->>DB: Mark Node1 replica SUSPECT/CORRUPTED + enqueue RepairJob
            Coord->>Node2: GET /internal/v1/chunks/{gen_id} (fallback)
            Coord->>Coord: Verify PayloadDigest + AEAD + PlaintextDigest
        end
        Coord-->>Client: Stream verified plaintext chunk bytes
    end
    Coord->>Coord: Unpin generation_ids
```

---

## 2. Integrity & Retry Semantics

1. **Three-Stage Verification Per Chunk:**
   - Verify `PayloadDigest` (BLAKE3 of received encrypted envelope) matches metadata.
   - Authenticate and decrypt using `XChaCha20-Poly1305` with bound AAD (`chunk_id`, `generation_id`, `plaintext_digest`, `plaintext_len`).
   - Verify decrypted bytes match `PlaintextDigest` (BLAKE3).
2. **Bounded Fallback:** For each chunk, the coordinator tries each distinct `CONFIRMED` replica on accessible nodes at most once. It never retries a replica that failed cryptographic verification in the same request.
3. **Never Return Corrupted Data:** If all accessible replicas fail verification or are unreachable, the coordinator aborts the stream immediately.

---

## 3. Interruption & Client Publishing Contracts

- **Mid-Stream Failure After `200 OK`:** Once HTTP headers are sent, the coordinator cannot switch to a JSON error body. It terminates the chunked HTTP stream abruptly (incomplete `Content-Length`).
- **CLI Contract:** `meshdrive download` streams into a sibling temporary file (`<output>.meshdrive.part`), verifies total byte count == `Content-Length` and full-file BLAKE3 digest == `X-MeshDrive-File-Digest`, and only then atomically renames to `--output` (refusing to overwrite existing files without `--force`).
- **Browser Contract:** Standard browser downloads (`<a download>` / native save) cannot perform client-side atomic rename or post-download BLAKE3 verification; browsers detect truncated `Content-Length` as a network failure. The Web UI must honestly label this limitation and never claim client-side cryptographic verification for browser-native downloads.
- **Active Download Protection:** While a download is streaming, the coordinator holds an in-memory pin on the file's `generation_id`s; physical GC refuses to mark any pinned generation for deletion.
