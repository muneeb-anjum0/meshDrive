# Technology Stack & Engineering Workflow

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Technology Stack Review

| Technology | Purpose | Alternatives Considered | Limitations / Notes | Earliest Phase |
|---|---|---|---|---|
| **Rust (stable)** | Core services & CLI | Go, C++ | Compile times; requires `rustup` install | Phase 1 |
| **Tokio + Axum** | Async runtime & HTTP APIs | Actix-web | Keep handlers thin; offload blocking FS/CPU via `spawn_blocking` | Phase 3 |
| **Reqwest (`rustls-tls`)** | Coordinator→Node & CLI HTTP client | `hyper` directly | Disable default OpenSSL features; disable auto-redirects for node client | Phase 4 (or 3) |
| **SQLx + SQLite** | Persistent coordinator metadata | `rusqlite`, Postgres | Single-writer WAL contention; use short transactions + `busy_timeout` | Phase 3 |
| **BLAKE3** | Plaintext & payload hashing | SHA-256 | Fast parallel hashing; digest reveals chunk equality in dedup DB | Phase 2 |
| **chacha20poly1305 + zeroize** | Authenticated XChaCha20-Poly1305 encryption | AES-256-GCM | 24-byte random nonces make collisions unlikely; `zeroize` is best-effort | Phase 6 |
| **Clap + Serde + TOML + Tracing + thiserror/anyhow** | CLI, config, serialization, logs, errors | `argh`, `log` | Redact all secrets in `Tracing`/`Debug` | Phase 1–8 |
| **utoipa + openapi-typescript** | Contract-first/Rust-first OpenAPI & TS types | Hand-written TS types | Adds derive macros; prevents API drift | Phase 3 / 9 |
| **React + TS + Vite + Tailwind + Vitest + Playwright** | Web UI & frontend testing | Svelte, Next.js | Verify Vite/Playwright compatibility with Node v24 | Phase 9 |

### SQLx Query Strategy
Use **runtime parameterized `sqlx::query` / `sqlx::query_as`** during early phases to avoid requiring `sqlx-cli` or `.sqlx/` offline cache regeneration on every schema tweak, paired with mandatory integration tests against real SQLite migrations. Compile-time `query!` with `.sqlx/` offline cache may be adopted once schema churn stabilizes.

---

## 2. Engineering & CI Workflow

- **Branching:** Keep `main` verified and green. Use focused branches (`feat/phase-XX-...`, `fix/...`, `docs/...`).
- **Commits:** Conventional commits (`feat(storage): ...`, `fix(repair): ...`, `docs(adr): ...`).
- **CI Checks (Introduced Incrementally):**
  - Phase 1+: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace --locked`.
  - Phase 4+: Isolated 3-node Docker Compose integration suite (explicitly cleaning only test containers/volumes).
  - Phase 9+: `npm ci`, `tsc --noEmit`, `vitest`, `vite build`, `playwright`.
  - Phase 10+: `cargo-audit` / `cargo-deny` dependency & license checks.
