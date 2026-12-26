# ADR 0015. Replicated generations and durable confirmation

Accepted for Phase 5. Supersedes the single-owner policy in [ADR 0014](0014-remote-storage.md). Its private credentials, owner binding and explicit transport modes remain in effect.

## Context

One destination left every file dependent on every owner. A check of free space before a network request also allowed two uploads to act on the same observation.

## Decision

Pin a requirement to each file and derive the maximum across live references. Preserve existing RF1 files. Use RF2 by default remotely and allow 1 through 5. Make SQLite the authority for distinct placements, reservations and commit evidence. Rank eligible nodes by new known failure domain, remaining space and UUID. Verify existing copies and extend only for an active upload. Keep the canonical generation and bytes.

A reservation spends observed capacity before the request. An epoch fences overlapping observations. Dispatch makes the debit non-refundable until the outcome is established. The coordinator accepts durable publication or matching owner-bound verification. The final manifest transaction rechecks descriptors and distinct evidence. See the [state transitions and accounting](../architecture/replication-placement.md).

## Consequences

A node can finish writing even when SQLite never publishes the file. Requiring a quorum smaller than the requested RF would break the upload contract. Rolling back remote files would risk deleting shared or late-arriving payloads. Keep excess copies and uncertain charges. Read from independently validated owners and expose degraded health separately from historical receipts. Only explicit uploads can extend a generation. This release has no repair daemon, automatic expiry of uncertain writes or physical deletion.
