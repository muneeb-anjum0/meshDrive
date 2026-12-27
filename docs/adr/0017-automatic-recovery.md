# ADR 0017. Repair immutable encrypted generations through the existing ledger

Accepted in Phase 7. Extends [placement](0015-replication.md) and [authenticated storage](0016-authenticated-storage.md).

A confirmed PUT establishes a historical placement. A health check establishes reachability for a short period. Neither verifies the bytes that would be copied today. Separate the receipt, transport health, latest integrity check and current file requirements. Retain failed observations and allow a subsequent authenticated GET to establish recovery.

Use the coordinator singleton and SQLite. A partial unique index limits a generation to one unfinished job. Each attempt gets a fresh internal upload owner with no client idempotency key or file. The job claim, owner and attempt link commit together. Transfer endpoints exclude these internal rows. This lets existing reservation triggers protect capacity, preserve ambiguous outcomes and release undispatched work on abort. Competing foreground extension and maintenance share the same generation stripe. The database remains authoritative across restart.

Copy a complete verified MDCH envelope. A different nonce would change the physical descriptor behind older receipts. Preserve every byte and read back a replacement before confirmation. Require new evidence from active peers following a drain request. Retirement excludes the old identity from automatic reads and writes while retaining records and files.

An unavailable node may return with intact copies. Retain excess copies. An object absent from a restored database may belong to a newer file. A delayed request may publish after a negative probe. The protocol cannot fence deletions against those cases or every active reader. Physical reclamation in the early design is deferred. Use a bounded report over known metadata only.

The design trades additional verified GETs, database history and potentially stranded capacity for fail-closed recovery. It requires at least one authentic recorded source, a usable key and enough eligible nodes. See [operator semantics](../architecture/recovery-repair.md).
