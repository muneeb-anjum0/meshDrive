# ADR-0004: Fixed-Size Content-Addressed Chunking and Immutable Generations

- **Status:** Accepted
- **Context:** Files must stream with bounded memory, deduplicate identical chunks safely, and avoid races where stale deletes remove newly re-uploaded chunks.
- **Decision:** Split files into fixed 4 MiB chunks hashed with BLAKE3 (`PlaintextDigest`). Separate logical `ChunkId` (keyed by `PlaintextDigest`) from physical `ChunkGenerationId` (UUIDv4). Storage nodes store and delete by `ChunkGenerationId` only.
- **Alternatives:** Content-defined chunking (CDC / FastCDC), or addressing physical files directly by `PlaintextDigest`.
- **Rationale:** Fixed-size chunking is deterministic, simple, and sufficient for MVP. Separating `ChunkGenerationId` prevents stale deletion requests from colliding with newly uploaded identical content.
- **Consequences:** Insertions/deletions at the start of a file shift chunk boundaries (lower dedup than CDC); metadata tracks both `chunks` and `chunk_generations`.
- **Risks:** None for MVP; clean upgrade path.
- **Reconsideration:** CDC can be introduced in a future manifest version without changing `ChunkGenerationId` storage semantics.
