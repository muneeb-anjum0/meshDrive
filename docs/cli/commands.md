# MeshDrive command reference

Build on Linux with the pinned toolchain. Run `cargo install --locked --path crates/meshdrive-cli` from the checkout, or `cargo build --locked --workspace` and use `target/debug/meshdrive`. The SDK is a separate workspace library. Run `cargo doc --locked -p meshdrive-client --no-deps --open` for the compiled client example. See [setup](../../README.md), [HTTP coverage](api.md) and [data flows](../architecture/client.md).

## Configure access

Use a coordinator administrator bearer and a PEM file containing one trusted CA certificate. Obtain both through a trusted channel. The CLI has no use for the CA signing key, cluster master key or node tokens.

```bash
meshdrive init --profile lab --endpoint https://127.0.0.1:9443 --ca-cert "$HOME/lab/ca.pem"
meshdrive --profile lab login
meshdrive --profile lab doctor
meshdrive --profile lab config show
```

Use the actual host and published port. Interactive login reads hidden input from a terminal. For automation use `login --token-file PATH` or `login --token-stdin < PATH`. The former checks the source file permissions. With stdin, the caller controls access to the pipe or file. Limit input to one nonempty printable ASCII bearer, up to 4096 bytes including any newline. No raw token option or token environment variable exists. Login checks cluster access before storing the credential. Logout removes the local copy for the selected profile. Rotate the server credential separately if compromised.

The default path is `$XDG_CONFIG_HOME/meshdrive/config.toml` or `$HOME/.config/meshdrive/config.toml`. Choose a dedicated private directory with mode 0700. The CLI creates missing directories for init. It requires user-owned regular config and credential files with mode 0600 or 0400 and a single hard link. A directory lock serializes CLI edits, failing if busy. Temporary writes use private files, file synchronization, atomic publication and directory synchronization. A sync failure after rename can leave the new version visible. Keep the directory and ancestors under trusted control.

```toml
version = 1

[profiles.lab]
endpoint = "https://127.0.0.1:9443"
ca_cert = "/home/example/lab/ca.pem"
timeout = 60
```

Profile names contain 1 to 64 ASCII letters, digits, underscores or hyphens. Repeat init with a new name to add one. Existing profiles are protected. Unknown fields, malformed profiles and unsupported versions fail closed. Back up settings and create a new file with init for incompatible versions. No automatic migration runs.

|Global option|Environment|Default|
|---|---|---|
|`--config`|`MESHDRIVE_CONFIG`|XDG path|
|`--profile`|`MESHDRIVE_PROFILE`|default|
|`--endpoint`|`MESHDRIVE_ENDPOINT`|selected HTTPS origin|
|`--ca-cert`|`MESHDRIVE_CA_CERT`|selected CA path|
|`--timeout`|`MESHDRIVE_TIMEOUT`|profile seconds, initially 60|

Explicit options override environment, then profile, then defaults. Init persists supplied settings and resolves CA paths to absolute paths. `config show` and `config get KEY` report effective values. `config validate` checks local settings and CA. `config set KEY VALUE` updates one stored value without persisting transport overrides. Keys are `endpoint`, `ca-cert` and `timeout`. Logout only uses the config and profile selectors. Each hidden `.meshdrive-*.credential` file is scoped to one config filename and profile and contains the bearer in plaintext with hashes of the endpoint and CA bytes. Changing either requires matching credentials. Review overrides before supplying a new token. Root and a compromised user account can read these files.

## Commands

Arguments in capitals stand for user values. Use `--help` at any level and `--version` at the root.

|Command|Result or action|
|---|---|
|`init`, `login`, `logout`|Local profile and credential lifecycle as above|
|`config show`, `config get KEY`, `config set KEY VALUE`, `config validate`|Local settings|
|`doctor`, `status`|Run secure probes and report profile, protocol, readiness and authenticated cluster summary. A successful request only proves current access. Inspect the counters for degradation.|
|`upload PATH [--name NAME] [--replicas N]`|Regular file, logical basename by default, RF 1 through 5, coordinator default if omitted|
|`download ID [--output PATH] [--overwrite]`|Verified file, safe remote basename by default. Specify a filename, with an existing parent.|
|`ls`, `search QUERY`|Committed files, escaped SQLite LIKE substring, 1 to 255 UTF-8 query bytes|
|`inspect ID [--manifest]`|File metadata including logical bytes and RF. The optional manifest has a truncation flag.|
|`rename ID NAME`|Change the logical name|
|`rm ID [--yes]`|Remove one logical reference. Shared copies remain and physical reclamation is disabled.|
|`verify ID`|Whole-file status and per-replica checks. In secure mode verified copies pass authenticated decoding. Counts can include multiple checks per chunk.|
|`nodes list`, `nodes inspect NODE`|Identity, intent, health, quota and capacity observations. A poll cannot guarantee free space at allocation.|
|`nodes register NODE --name NAME --url HTTPS_ORIGIN --credential-ref PATH [--failure-domain LABEL]`|Enroll through the coordinator. PATH is the coordinator-side state_dir/credentials/NODE reference, e.g. `/data/state/credentials/NODE` in Compose. Provision that file separately. Check identity and endpoint before enrollment.|
|`nodes drain NODE`, `nodes drain-status NODE`|Request evacuation or inspect dependencies. During drain, affected minus remaining counts currently covered generations. Blocked counts concern jobs on referenced generations. Capacity blocking can mean no eligible destination.|
|`nodes cancel-drain NODE`|Restore active intent. Previously placed copies can remain.|
|`nodes retire NODE [--yes]`|Request retirement. The coordinator rechecks safety at transition time.|
|`repairs list [--state STATE]`|Job array. Use PENDING, RUNNING, RETRY_WAIT, BLOCKED, COMPLETED or CANCELLED. Job times are Unix seconds.|
|`repairs inspect JOB`|Positive integer job ID, latest recorded source and reservation destination if available. An attempt alone does not prove a successful copy.|
|`repairs protection GENERATION`, `repairs evaluate GENERATION`|Read health or request evaluation and scrub scheduling. Obtain generation IDs from inspect with --manifest.|
|`repairs orphans`|Read classifications only|
|`transfers list`, `transfers inspect UPLOAD`|User upload history, byte counters, timestamp strings and error classification. Internal repairs and free-form failure details are excluded or suppressed.|
|`completion SHELL`|Generate static shell code without configuration or network access|

File, upload, node and generation IDs use MeshDrive UUIDs. File, node and transfer pages accept `--limit` (1 to 200, default 25) and `--offset` (default 0). Advance offset by the records returned, stopping at total or an empty result. Repair lists and orphans accept `--limit` (1 to 100, default 25) and `--after` (default 0, use last job_id or cursor). A page is a snapshot and concurrent edits can change later pages. Empty pages succeed.

For deletion and retirement, interactive mode requires typing `yes` after checking the ID. Use `--yes` for scripts, quiet mode and JSON. No wildcard deletion exists.

## Transfer guarantees

The SDK hashes a regular file from one open handle in 64 KiB blocks, rewinds and streams a second pass with expected length and BLAKE3. It rejects detected changes during preflight. Concurrent edits can produce a mixed first pass or changes outside the transmitted range. Keep sources stable. The coordinator checks both expectations before committing. Only a matching 201 COMMITTED response establishes success. Progress measures bytes offered to HTTP. AwaitingCommit means the client is waiting for a response. Ctrl+C stops local work. A missing acknowledgment can hide a successful write, so check transfers and file metadata before retrying. There are no automatic retries, resumable transfers or client-side placement decisions.

Downloads check committed metadata, response length, digest header, streamed byte count and whole-file BLAKE3. Staging uses a private sibling in a directory pinned through Linux `/proc/self/fd`. Directory links and destination symlinks are rejected. Use directories you control. Unsafe remote names require explicit output. After verification the client syncs the file, publishes without replacement by default, and syncs the directory. Explicit overwrite allows atomic replacement of a regular file. Errors before publication leave old data intact. A process kill or power loss can leave temporary files. Inspect them manually. Failure after publication can mean directory durability is uncertain.

## Scripting and diagnostics

`--json` emits a single result on stdout. Lists use the API objects or arrays in [the matrix](api.md). Upload returns FileMetadata. Download returns `file`, `output` and `verified`. Inspect wraps `file`. Deletion returns `file`, `logical_deletion` and `physical_gc`. Doctor and status share `profile`, `tls`, `protocol_version`, `authenticated`, `readiness` and `cluster`. Configuration get returns a JSON scalar. Treat remote strings as data and tolerate additive keys. Errors emit one stderr object with `error`, `message`, `exit` and nullable `server_code`. Verification findings still return their report on stdout for exit 5 or 8. Help, version and completion always use their native text formats.

`--quiet` suppresses human results and progress, keeping JSON and errors. `--verbose` adds a connection diagnostic outside JSON. Plain output respects `NO_COLOR` and `--no-color` by never emitting colors. Human output escapes control characters. Stage updates go only to terminal stderr when stdout is also a terminal. Use [the Python example](../../deploy/cli_roundtrip.py) for exit checking and binary comparison.

|Exit|Meaning and next check|
|---|---|
|0|Operation succeeded|
|1|Coordinator rejection, conflict, missing resource or bad protocol. Check error and server_code. For insufficient replicas, check active destinations and capacity.|
|2|Usage, invalid settings, unsupported name or missing confirmation. Check help and config validate.|
|3|Missing credential, authentication or authorization failure. Verify profile and trust settings before login.|
|4|Connection, TLS or timeout. Check origin, SAN, CA and readiness.|
|5|Integrity failure. Preserve the original and inspect verification.|
|6|Local path, permission, existing file or sync problem|
|7|Mutation outcome unknown. Reconcile before retrying.|
|8|Readable with replica deficit or currently unavailable. Inspect verification and repairs.|
|130|Interrupted locally. Remote work may continue.|

Connection establishment is limited to the smaller of 10 seconds and timeout. Timeout accepts 1 to 3600 seconds. Each probe and metadata request has a deadline. Transfers use a response header or inactivity deadline and bounded acknowledgment time, with no fixed full-body cutoff during progress. For long verification operations increase the metadata deadline. A proxy, redirect or HTTP downgrade cannot be selected as fallback.

Load completions into the current shell with `source <(meshdrive completion bash)` in Bash, `source <(meshdrive completion zsh)` after compinit in Zsh, `meshdrive completion fish | source` in Fish, or `meshdrive completion powershell | Out-String | Invoke-Expression` in PowerShell. Only load code generated by a trusted local build.
