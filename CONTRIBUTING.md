# Contributing to MeshDrive

Thank you for your interest in MeshDrive. The project is developed in controlled phases.

## Development Commands

From the repository root:

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
```

## Guidelines

- Follow the phase boundaries and architectural invariants in `docs/architecture/invariants.md`.
- Keep `unsafe` forbidden (`#![forbid(unsafe_code)]`) across workspace crates.
- Do not use `unwrap()` or `expect()` in production paths (tests are permitted where appropriate).
- Never commit secrets, keys, local databases, or machine-specific paths.
- Use focused branches and conventional commit messages (`feat(core): ...`, `docs(adr): ...`).
