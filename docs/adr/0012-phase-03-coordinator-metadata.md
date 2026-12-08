# ADR-0012: Phase 3 Coordinator, SQLx Runtime Queries, and Singleton Lock

- **Status:** Accepted
- **Context:** Phase 3 introduces the authoritative coordinator (`meshdrive-coordinator`), SQLite persistence, persistent deduplication, REST API, and startup reconciliation.
- **Decision:**
  1. **SQLx Runtime Parameterized Queries:** Use runtime parameterized `sqlx::query` / `sqlx::query_scalar` with embedded `sqlx::migrate!("./migrations")` and explicit typed row mapping, avoiding compile-time `sqlx-cli` or `.sqlx/` offline cache requirements on fresh clones.
  2. **SQLite Durability & Write Gate:** Configure `WAL`, `synchronous = FULL`, `foreign_keys = ON`, and `busy_timeout = 5000ms` per connection, paired with an in-process `tokio::sync::Mutex<()>` write gate around short write transactions to eliminate deferred `BEGIN` read-to-write `SQLITE_BUSY` upgrade deadlocks under concurrent uploads.
  3. **Stdlib Singleton Lock:** Use `std::fs::File::try_lock()` (stabilized in Rust) on `<state_dir>/coordinator.lock` with zero `unsafe` code, held until the HTTP server drains and the DB pool closes.
  4. **Local Payload Adapter:** Wrap `LocalPayloadStore` with a bounded `Semaphore` and `tokio::task::spawn_blocking` so blocking filesystem I/O never stalls Tokio worker threads.
  5. **Development-Mode Guardrails:** Require `development_mode = true` and loopback `bind_addr` in Phase 3 since payloads remain unencrypted (`development_plaintext_v1`).
- **Consequences:** Single-process write gate serializes short SQLite write transactions cleanly while allowing concurrent reads and parallel filesystem/hashing work.
