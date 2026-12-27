# Development Environment & Phase 1 Setup Plan

## Phase 8 implementation

The Linux CLI uses /proc/self/fd for pinned-directory publication. Build with `cargo build --workspace --locked`. Use `cargo test --locked -p meshdrive-client -p meshdrive-cli` for the standalone packages and `python3 deploy/test_cli.py` for local TLS tests with OpenSSL and Python 3.

## Phase 6 implementation

OpenSSL 3 provisions the temporary CA and certificate fixtures. See [secure operation](../security/secure-cluster.md). The current Linux environment supports Docker 29.10.2 and Compose 5.8.1. Python 3.11+, GNU binutils and glibc are used for the Compose demo. The historical environment survey follows.

See [ADR 0015](../adr/0015-replication.md) for the current contract. The original design below includes future capabilities.

## Design reference

> **Status:** Verified during Phase 0 non-destructive inspection.

## 1. Observed Environment State

| Component | Observed Result | Status |
|---|---|---|
| **Operating System** | Fedora Linux 45 (Workstation Edition), kernel `7.3.7-300.fc45.x86_64` | Ready |
| **Git** | `git version 2.56.1` (`main` branch, no commits yet; `origin` → `https://github.com/muneeb-anjum0/meshDrive.git`) | Ready |
| **Node.js / npm** | `node v24.22.3`, `npm 11.19.1` | Ready (for Phase 9) |
| **C Toolchain & SQLite** | `gcc 16.2.1`, `pkg-config 2.5.1`, `sqlite3 3.50.6` | Ready |
| **Rust (`rustup`, `rustc`, `cargo`)** | **Not installed** (absent from `PATH` and `~/.cargo/bin`) | **Required for Phase 1** |
| **Docker / Compose** | `Docker 29.10.1`, `Docker Compose v5.8.1` binaries present, **but** `/var/run/docker.sock` is unavailable (current agent session runs inside a non-systemd container sandbox without host Docker socket) | **Needed for Phase 4** |
| **GitHub CLI (`gh`)** | `gh version 2.104.0` (not authenticated) | Optional |
| **Just (`just`)** | Not installed | Optional |

---

## 2. Phase 1 Setup Plan (Requires Developer Execution / Approval)

1. **Install Rust via `rustup`** (official installer from `https://rustup.rs/`):
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   source "$HOME/.cargo/env"
   rustup component add rustfmt clippy
   ```
2. **Verify Rust Toolchain:**
   ```bash
   rustc --version && cargo --version && cargo clippy --version && cargo fmt --version
   ```
3. **Docker (Deferred to Phase 4):** On the Fedora host, verify `systemctl status docker` and ensure the user is in the `docker` group (or using rootless Docker) before Phase 4 multi-node Compose testing.
4. **GitHub CLI (When remote ops are desired):** Run `gh auth login` interactively; never paste tokens into source files or chat.
