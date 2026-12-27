# CLI Design (`meshdrive`)

The implemented interface is in the [Phase 8 command reference](../cli/commands.md). The following historical proposal uses superseded syntax.

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Command Tree

```text
meshdrive
├── init                         # Local coordinator/CLI config bootstrap
├── login                        # Authenticate and store token in ~/.config/meshdrive/credentials.toml
├── logout                       # Remove stored credentials
├── status                       # Cluster summary (health, capacity, RF, under-replicated count)
├── health                       # Coordinator /health and /ready check
├── upload <PATH> [--name NAME]  # Stream upload with progress bar
├── download <FILE_ID> -o <PATH> # Atomic temp-file download + full BLAKE3 verification
├── files
│   ├── list [--search Q] [--sort KEY]
│   ├── inspect <FILE_ID>        # Manifest chunks & replica locations
│   ├── rename <FILE_ID> <NEW_NAME>
│   └── delete <FILE_ID> [--yes] # Logical delete (requires confirmation unless --yes)
├── node
│   ├── add --name N --url U --quota Q [--domain D] [--token-file F]
│   ├── list
│   ├── inspect <NODE_ID>
│   ├── drain <NODE_ID> [--yes]
│   └── retire <NODE_ID> [--yes]
├── verify <FILE_ID>             # Trigger server-side chunk/replica scrub
├── replication
│   └── status
├── repair
│   ├── list
│   └── run
├── maintenance
│   └── gc --dry-run | --execute --yes
├── events [--limit N]
└── config
    └── show                     # Show active endpoint & non-secret config
```

## 2. Automation & Output Conventions

- **Global Flags:** `--json` (machine-readable output, zero decorative ANSI/spinners), `--endpoint <URL>`, `--timeout <SECS>`, `--yes` (non-interactive confirmation).
- **Stream Separation:** Normal output (JSON or tables) goes to `stdout`; progress bars, prompts, and diagnostics go to `stderr`.
- **Exit Codes:** `0` Success, `1` General/internal error, `2` Invalid arguments/input, `3` Auth failure, `4` Not found, `5` Conflict/capacity/RF error, `6` Network/timeout error, `130` Ctrl+C interrupted.
- **Secret Hygiene:** Never accepts tokens as CLI arguments (uses prompt, `stdin`, `--token-file`, or `MESHDRIVE_TOKEN`), never prints tokens in `config show` or logs.
