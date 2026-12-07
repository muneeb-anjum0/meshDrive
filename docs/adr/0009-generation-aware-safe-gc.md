# ADR-0009: Logical Deletion and Conservative Generation-Aware GC

- **Status:** Accepted
- **Context:** Immediate physical deletion on file delete or aggressive background GC risks permanent data loss if racing with deduplication, active downloads, or delayed network delete requests.
- **Decision:** Separate logical deletion (`files.state = 'DELETED'`) from physical reclamation. Physical GC requires: (1) zero committed `file_chunks`, zero active `upload_chunks`, and zero in-memory download pins; (2) retention grace period elapsed; (3) atomic SQLite transition to `DELETING`; (4) targeting specific `ChunkGenerationId`s; and (5) explicit admin dry-run + confirmation in MVP.
- **Alternatives:** Reference-count columns updated on upload/delete, or automatic background deletion immediately on file delete.
- **Rationale:** Authoritative join queries + `ChunkGenerationId` UUIDs + `DELETING` state eliminate ref-count drift and stale-delete resurrection races.
- **Consequences:** Deleted files continue consuming disk space until an admin runs `maintenance gc --execute` (explicit MVP trade-off favoring data safety over immediate reclamation).
- **Risks:** Disk fills if operator never runs GC; surfaced clearly in Dashboard/CLI capacity views.
- **Reconsideration:** Enable scheduled automatic GC post-MVP once Phase 11 race tests prove zero false-positive deletions.
