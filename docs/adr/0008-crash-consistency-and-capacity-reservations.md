# ADR-0008: Crash Consistency, Ambiguous Writes, and Capacity Reservations

- **Status:** Accepted
- **Context:** Remote node writes cannot participate in SQLite transactions. A timeout or crash can leave a chunk persisted on a node without a committed DB record, or concurrent uploads can overcommit a node's quota.
- **Decision:** Persist `capacity_reservations` (`RESERVED` → `IN_FLIGHT` → `CONFIRMED`/`UNCERTAIN`/`RELEASED`) in SQLite before HTTP `PUT`, never hold DB write transactions across HTTP calls, reconcile `UNCERTAIN` writes via idempotent `HEAD` checks, and enforce quotas independently on each storage node (`507`).
- **Alternatives:** Optimistic placement without reservations (races under concurrency) or distributed 2PC (excessive complexity).
- **Rationale:** Bounded, crash-recoverable accounting without distributed locks; node-side quota enforcement acts as the final safety net.
- **Consequences:** Startup reconciliation is required on coordinator restart to abort stale `PENDING`/`RECEIVING` uploads and reconcile `UNCERTAIN` reservations.
- **Risks:** Brief temporary capacity over-reservation until `UNCERTAIN` reconciles.
- **Reconsideration:** Tune reconciliation intervals based on Phase 11 fault-injection tests.
