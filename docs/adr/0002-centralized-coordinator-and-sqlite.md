# ADR-0002: Centralized Coordinator, SQLite Metadata, and Singleton Lock

- **Status:** Accepted
- **Context:** Distributed metadata consensus (Raft/Paxos) adds substantial complexity and is an explicit MVP non-goal (§6). However, metadata must remain ACID-consistent across restarts, and accidental dual-coordinator execution must be prevented.
- **Decision:** Use a single authoritative coordinator process backed by local SQLite (WAL mode, `foreign_keys = ON`, `busy_timeout = 5000`), guarded by an exclusive `flock` on `<state_dir>/coordinator.lock` and startup reconciliation of incomplete uploads.
- **Alternatives:** Embedded Raft (`openraft`), external PostgreSQL, or decentralized gossip metadata.
- **Rationale:** SQLite provides zero-dependency ACID transactions and relational constraints (`UNIQUE`, `FOREIGN KEY`) ideal for manifests and chunk claims. `flock` prevents accidental multi-process corruption on the same host.
- **Consequences:** Coordinator is a single point of failure and data-plane bottleneck; SQLite requires local POSIX storage (not NFS) and `sqlite3 .backup` for backups.
- **Risks:** SQLite write contention under heavy concurrency; mitigated by keeping write transactions short and never holding locks across HTTP calls.
- **Reconsideration:** Revisit if multi-coordinator high availability becomes a post-MVP requirement.
