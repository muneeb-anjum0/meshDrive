# ADR-0001: Rust as Primary Language and Lean 7-Crate Workspace

- **Status:** Accepted
- **Context:** MeshDrive requires predictable memory usage, safe concurrency, strong type-system invariants, and single-binary deployment for coordinator, storage node, and CLI.
- **Decision:** Implement core services and CLI in stable Rust, organized into 7 crates: `meshdrive-core`, `meshdrive-protocol`, `meshdrive-storage`, `meshdrive-client`, `meshdrive-coordinator`, `meshdrive-node`, and `meshdrive-cli`. Consolidate crypto into `meshdrive-core` and SQLite metadata into `meshdrive-coordinator`.
- **Alternatives:** Go (weaker type-level invariants/ownership), C++ (memory safety risks), or 10+ micro-crates (excessive Cargo boilerplate early on).
- **Rationale:** Rust's ownership model, `Result` error handling, `tokio` async ecosystem, and `#![forbid(unsafe_code)]` directly support data-integrity and security goals without premature crate fragmentation.
- **Consequences:** Longer compile times; requires `rustup` installation in Phase 1.
- **Risks:** Over-abstracting traits across crates; mitigated by keeping `meshdrive-core` free of I/O frameworks.
- **Reconsideration:** Split `crypto` or `metadata` into separate crates only if external consumers require them independently.
