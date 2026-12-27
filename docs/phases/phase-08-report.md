# Phase 8 engineering report

## A. Executive summary

Complete against the 126 local acceptance criteria. The `meshdrive` binary and `meshdrive-client` SDK cover secure coordinator operations. The implementation preserves server ownership of encryption, deduplication, placement, reservations and repair. No browser work was started.

## B. Initial audit and baseline

The checkout began clean on main. After fetching, HEAD and origin/main both pointed at `2aa4f7882eb9f08299570cdd66758cafdc5000e7`. [Phase 7 hosted CI](https://github.com/muneeb-anjum0/meshDrive/actions/runs/52086546051) completed successfully. The baseline ran the nine commands in M plus RF1, native and Docker legacy, secure and recovery demonstrations. All passed with 109 Rust tests, zero failed or ignored. RustSec scanned 278 packages with one Chrono maintenance warning. No baseline failure blocked implementation. Two missing contracts concerned Unicode upload headers and individual recovery attempts.

## C. Client architecture

[ADR 0018](../adr/0018-client.md) describes dependency choices. Clap handles commands and the CLI owns local settings, terminal I/O, authorization prompts and exit status. The SDK owns HTTP, validation and verified file transfers. The SDK has no printing, SQLite or node transport dependencies. `cargo tree --locked -p meshdrive-client` confirmed the separate graph. Eight [client diagrams](../architecture/client.md) cover these flows.

## D. API coverage

The [operation matrix](../cli/api.md) maps each route to authentication, input, result, SDK and CLI operations. The coordinator now accepts a single hex-encoded UTF-8 filename header as an alternative to ASCII. A protected job lookup reads the job and latest attempt in one transaction. Drain observations add affected, blocked and capacity-blocked counts. Existing intent transitions and safety gates remain authoritative. No schema migration was introduced.

## E. Configuration and authentication

Version 1 TOML profiles support explicit options, environment and profile settings in descending priority. See [configuration and commands](../cli/commands.md). Updates lock the private directory and use same-directory persistence and synchronization. Login accepts a hidden prompt, protected file or explicit piped input. Validation precedes saving a separate restricted credential bound to the profile, endpoint and CA. Logout removes the local file. It cannot revoke a server token.

## F. Transport security

One explicit CA, TLS 1.3, certificate identity validation, HTTPS origins and typed path segments are required. The SDK disables proxy discovery, redirects and request retries. Health and readiness precede bearer use. The connection deadline is capped at ten seconds. Each metadata operation, transfer idle interval and upload acknowledgment has a configurable bound. JSON is limited to 4 MiB for success and 16 KiB for structured error responses. Raw diagnostics are suppressed.

## G. Upload implementation

The SDK prehashes from the opened source and rewinds for a 64 KiB streaming pass. It checks first-pass length and modification time. Expected size and BLAKE3 protect the coordinator commit against differing second-pass bytes. Source snapshots are outside this contract. Progress denotes local body supply. A matching committed 201 is required. A lost or inconsistent acknowledgment produces uncertainty. Ctrl+C signals local cancellation. Consult transfers before retrying.

## H. Download implementation

After inspection, the client validates the destination and pins its directory, streams into a private sibling, checks length and BLAKE3 against metadata and response headers, then syncs and publishes. Atomic no-replace protects a racing creator. Explicit overwrite permits a regular destination. Drop removes staging after recoverable failure and cancellation. Parent sync failure after publication is reported separately.

## I. Administrative functionality

Status and doctor read readiness and cluster observations. Node enrollment uses the existing coordinator credential reference. Drain status reports remaining dependencies, outstanding writes and blocked jobs. Job details expose recorded node identities only. Evaluation requests coordinator action. User transfer history excludes internal repair owners. No forced repair or physical deletion operation exists.

## J. CLI output contract

The [reference](../cli/commands.md) defines paginated shapes, human output, shell installation and all exit codes. JSON uses one result on stdout, operational errors on stderr. Verification findings can return a nonzero code with a structured result. The [script](../../deploy/cli_roundtrip.py) checks exit codes, extracts the committed ID and verifies a byte comparison.

## K. Security review

Reviewed origin parsing, credential input, file modes and ownership, request construction, retry policy, response bounds, terminal controls, atomic publication and cancellation. Local TLS fixtures use a private CA generated at runtime. Tests include redirect traps, wrong authority and SAN, missing or malformed responses, terminal echo state, a reflected credential, hard links, directory substitution and a forced local write failure. This is an engineering self-review.

## L. Implementation matrix

|Subsystem|Initial state|Change and final evidence|
|---|---|---|
|Transport|Node clients only|S/lib authenticated public API session, TLS fixture|
|Profiles|No CLI settings|L/config and P/tls, isolated profile and lock tests|
|Files|HTTP routes and ASCII upload names|C/api and S/streaming, Unicode and exact byte comparisons|
|Operations|Server DTOs, limited recovery lookup|P/recovery, C/recovery_api and S/operations, live repair and retirement|
|Interface|No CLI|L/args, L/main and L/output, process tests and JSON script|
|Deployment|Server smoke tests|deploy/demo.py exercises host CLI against native processes and Compose|
|Documentation|Design proposal|Current reference, ADR, diagrams and route coverage|

## M. Verification evidence

Local Fedora environment included Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100, Git 2.56.1, GCC 16.2.1, pkg-config 2.5.1, SQLite 3.50.6, Docker 29.10.2, Compose 5.8.1, Python 3.15.3, OpenSSL 4.0.4, Node 24.22.3 and npm 11.19.1.

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo build --workspace --release --locked
cargo run -p meshdrive-storage --example local_demo --locked
cargo run -p meshdrive-coordinator --example coordinator_demo --locked
git diff --check
python3 deploy/demo.py --rf1
python3 deploy/demo.py --legacy
python3 deploy/demo.py --legacy --docker
python3 deploy/demo.py
python3 deploy/demo.py --docker
python3 deploy/demo.py --recovery
python3 deploy/demo.py --docker --recovery
python3 deploy/test_cli.py
python3 deploy/demo.py --cli
python3 deploy/demo.py --cli --docker
/tmp/a8/bin/cargo-audit audit
python3 deploy/render_mermaid.py /opt/microsoft/msedge/msedge /opt/antigravity-ide/resources/app/node_modules/mermaid/dist/mermaid.min.js
```

All 21 commands completed successfully. Rust reported **118 passed, 0 failed, 0 ignored**, including the original 109, four SDK unit tests, three binary integration tests, one coordinator header regression and one compiled SDK example. The Python TLS suite passed **15 of 15** separately. Both examples, all seven historical deployment scenarios and both new CLI scenarios passed. Formatting, locked check, strict all-target Clippy, debug and release builds and whitespace checks passed. cargo-audit 0.23.0 reviewed 290 locked packages with zero reported vulnerabilities and one unchanged maintenance warning for Chrono 0.4.45 (RUSTSEC-2026-0543, no fixed upgrade listed). Mermaid rendered **59 of 59** blocks. The CI workflow includes the new scenarios and retains read-only repository permissions.

## N. Native and Docker demonstrations

Each run used a fresh coordinator and three independent nodes. The host CLI used an isolated configuration with `--json`. The Compose run checked user, environment, mounts, read-only service filesystems and network isolation. [The executable sequence](../../deploy/demo.py) covers init, login with a protected file, nodes register, doctor, status, upload with RF2, ls, search, inspect with manifest, download, verify, rename, deduplication and transfer lookup.

|Run|Committed file ID|Bytes|Source SHA-256 for run identification|
|---|---|---:|---|
|Native|`bcd542be-5f44-45ad-93b0-6bb4cbc747f7`|300000|`9e77a5bce2bc7e2c373a1b9d7302d182c3c124d10346dea542c739c42b56011f`|
|Compose|`7310ee50-444f-4409-9f43-f6d55ab638c1`|300000|`27c36cab693a3f649cdc7fc6d9cfc441a238691d1c78d2ca495723c6e7c6b761`|

The test compared actual bytes after download, loss of an owner, restart and deletion of the first logical reference. Matching manifest generations and three distinct generations established reuse. It checked the completed repair's source and replacement destination, observed restored protection, cancelled an initial drain, restricted a spare's real quota, observed capacity blocking, rejected unsafe retirement and then restored capacity and retired safely. Additional payloads included 8192 bytes, zero bytes and 4,194,305 bytes. The SDK verifies BLAKE3. SHA-256 above identifies the random fixture only.

## O. Acceptance matrix

Source abbreviations refer to `crates/meshdrive-` packages. S means client, L cli, C coordinator and P protocol. A module such as S/lib denotes `crates/meshdrive-client/src/lib.rs`. Named Python tests refer to `deploy/test_cli.py` with the `test_` prefix omitted. Live evidence refers to N. All results are local unless explicitly identified as hosted.

|#|Criterion|Result|Source|Evidence and scope|
|---:|---|---|---|---|
|1|The reusable client SDK exists.|PASS|S/lib|Compiled public client example and standalone package tests|
|2|The CLI binary exists.|PASS|L/main|Help, version and live binary execution|
|3|The CLI depends on the SDK.|PASS|L/Cargo.toml|Cargo tree and dispatch through Client|
|4|The SDK remains independent of terminal formatting.|PASS|S/lib, S/streaming|No terminal dependencies or output calls. Callbacks carry typed stages|
|5|Shared protocol DTOs are reused appropriately.|PASS|P/api, P/node, P/recovery|Typed deserialization in both secure demos|
|6|The client does not access authoritative SQLite metadata directly.|PASS|S/Cargo.toml|Standalone cargo tree contains no SQLx|
|7|The client does not access node storage directories directly.|PASS|S/operations|Only coordinator paths. Demo harness separately adjusts node quota|
|8|Existing coordinator authority is preserved.|PASS|C/api, C/recovery_api|Existing bearer middleware and retirement gates exercised|
|9|Public API coverage is documented.|PASS|docs/cli/api.md|Route comparison with both routers|
|10|Existing API compatibility is preserved.|PASS|C/api|Historical examples and seven regression demos. New features require current server|
|11|Versioned configuration is supported.|PASS|L/config|Unsupported version rejection in commands.rs|
|12|Multiple profiles are supported.|PASS|L/config|credentials_and_profiles creates two isolated profiles|
|13|Configuration precedence is deterministic.|PASS|L/config|credentials_and_profiles checks flag over environment over stored value|
|14|Invalid configuration is rejected.|PASS|L/config|missing_and_untrusted_profiles_fail_closed and invalid origin|
|15|Configuration updates are atomic.|PASS|L/config|Private sibling, sync, persist, directory sync and config_lock_and_bad_token_file|
|16|Configuration writes preserve existing valid data on failure.|PASS|L/config|Failed endpoint update leaves identical bytes. A post-rename sync error can leave new data visible|
|17|Credentials are stored separately from ordinary settings.|PASS|L/config|credentials_and_profiles checks saved TOML|
|18|Credential storage uses appropriate permissions.|PASS|L/config, P/tls|Mode, hard-link and symlink checks in credentials_and_profiles|
|19|Interactive credential input does not echo secrets.|PASS|L/config|interactive_hidden_input checks terminal echo before, during and after input|
|20|Automation credential input is supported safely.|PASS|L/config|Piped input in TLS tests and protected token file in both demos|
|21|Credentials are not accepted as ordinary raw command arguments.|PASS|L/args|rejected_argument_is_not_echoed|
|22|Credentials are excluded from logs.|PASS|L/output, S/lib|Static diagnostics and subprocess output checks|
|23|Credentials are excluded from JSON output.|PASS|L/main|output_and_injection includes reflected credential|
|24|Logout semantics are accurately documented.|PASS|L/config|Both demos log out and lose access. No server revocation|
|25|Unsafe credential-file handling is rejected.|PASS|P/tls, L/config|Single-link, ownership, type and mode checks with negative tests|
|26|TLS 1.3 is preserved in secure mode.|PASS|S/lib|TLS 1.3 minimum on both local fixture and live services|
|27|Trusted CA configuration works.|PASS|S/lib|Explicit CA works in native and Docker runs|
|28|Certificate identity validation works.|PASS|S/lib|tls_and_connection_errors uses incorrect SAN|
|29|Invalid certificates are rejected.|PASS|S/lib|Wrong authority and empty trust store rejected|
|30|Secure mode rejects HTTP downgrade.|PASS|S/lib|rejects_ambiguous_origins and failed HTTP profile edit|
|31|Redirects are not followed.|PASS|S/lib|protocol_boundaries records no redirect target|
|32|Endpoint validation is implemented.|PASS|S/lib|Ambiguous origin suite covers paths, ports, numeric hosts and userinfo|
|33|Connection timeouts are bounded.|PASS|S/lib|Connect bound and refused socket in tls_and_connection_errors|
|34|Transfer stalls are bounded.|PASS|S/streaming|upload_stall_is_uncertain and stalled download in publication|
|35|Malformed responses produce typed errors.|PASS|S/lib|protocol_boundaries malformed JSON and unexpected success status|
|36|Metadata responses are bounded.|PASS|S/lib|4 MiB ceiling, oversized fixture|
|37|Error responses are bounded.|PASS|S/lib|16 KiB ceiling, oversized error fixture|
|38|Protocol incompatibility is handled explicitly.|PASS|S/lib|Incompatible health version rejected before authenticated request|
|39|Uploads stream file data.|PASS|S/streaming|64 KiB pull stream and stalled 16 MiB source|
|40|Empty files are supported.|PASS|S/streaming|Both demos upload, download and verify zero bytes|
|41|Multi-chunk files are supported.|PASS|S/streaming|Three-entry manifest in both demos|
|42|Large files do not require full-file memory allocation.|PASS|S/streaming|Fixed source buffer, streamed body, 4 MiB plus one round trip. No peak RSS benchmark|
|43|Replication requirements are validated.|PASS|S/streaming|RF6 local rejection and RF5 coordinator rejection|
|44|Unicode filenames are handled.|PASS|S/streaming, C/api|UTF-8 name with spaces and punctuation, malformed header unit test|
|45|Upload progress is accurate.|PASS|S/streaming, L/output|Byte counters track hashing and HTTP handoff only|
|46|Upload success requires authoritative commitment.|PASS|S/streaming|bad_commit rejects RECEIVING and real demos return COMMITTED|
|47|Insufficient capacity is reported correctly.|PASS|S/lib, L/output|Live 507 insufficient replicas, spare quota blocked|
|48|Upload cancellation is handled safely.|PASS|L/main|cancel_awaiting_commit returns 130 and no success output|
|49|Ambiguous upload outcomes are reported honestly.|PASS|S/streaming|lost_ack_and_early_close returns 7 after body receipt|
|50|Unsafe automatic mutating retries are prevented.|PASS|S/lib|Explicit no-retry policy and one POST per attempt observed|
|51|Downloads stream file data.|PASS|S/streaming|Streaming response loop and multi-chunk live comparisons|
|52|Expected file length is verified.|PASS|S/streaming|Metadata, header and observed count in publication|
|53|Whole-file digest is verified.|PASS|S/streaming|BLAKE3 mismatch for equal-length incorrect data|
|54|Truncated responses are rejected.|PASS|S/streaming|Truncated fixture, preserved original|
|55|Unexpected trailing bytes are rejected.|PASS|S/streaming|Trailing payload fails length check. HTTP framing defines body boundary|
|56|Temporary download files are safely created.|PASS|S/streaming|Exclusive tempfile inside pinned directory|
|57|Final publication is atomic.|PASS|S/streaming|File sync, atomic publication, parent sync and parent_substitution|
|58|Existing destinations are protected by default.|PASS|S/streaming|Existing regular destination refused by default|
|59|Explicit overwrite requires authorization.|PASS|L/args, S/streaming|Explicit overwrite succeeds in publication|
|60|Existing destination data survives failed replacement.|PASS|S/streaming|local_write_failure enforces a one-byte file limit|
|61|Failed downloads do not appear complete.|PASS|S/streaming|Truncation, corruption and stall leave original and directory entries unchanged|
|62|Cancellation cleans up temporary state safely.|PASS|L/main, S/streaming|cancel_download checks filesystem and exit 130. SIGKILL cannot run destructors|
|63|Unsafe remote filenames are rejected.|PASS|S/operations|remote_basename_policy and unsafe remote traversal fixture|
|64|Destination symlink risks are addressed.|PASS|S/streaming|publication and parent_substitution reject link redirection|
|65|Concurrent destination creation cannot bypass no-overwrite behavior.|PASS|S/streaming|concurrent_creation preserves competing creator|
|66|File listing works.|PASS|S/operations|Live empty and populated ls|
|67|Listing pagination is bounded.|PASS|S/operations|Limit 1 page and local maximum 200|
|68|File searching works.|PASS|S/operations|Live escaped query with Unicode, ampersand, space, plus and hash|
|69|File inspection works.|PASS|S/operations|Live bounded manifest and metadata inspection|
|70|File renaming works.|PASS|S/operations|Renamed Unicode file observed by ID|
|71|Logical deletion works.|PASS|S/operations|Deleted state observed and download refused|
|72|Destructive operations require appropriate confirmation.|PASS|L/main|rm and retirement require confirmation|
|73|Noninteractive deletion fails safely without authorization.|PASS|L/main|Demo subprocess stdin disabled, no flag returns 2|
|74|Shared deduplicated references remain protected.|PASS|C/api|Shared manifest equality and exact bytes after deleting first reference|
|75|Physical deletion is not falsely advertised.|PASS|L/main|Deletion result physical_gc false|
|76|File verification works.|PASS|S/operations|Real verification of zero, small and multi-chunk files|
|77|Verification distinguishes readability from full protection.|PASS|L/main|degraded_readability returns valid content with deficit and exit 8|
|78|Cluster status works.|PASS|S/operations|Three eligible nodes via authenticated status|
|79|Node listing works.|PASS|S/operations|Both demos list all three|
|80|Node inspection works.|PASS|S/operations|Owner identity checked by nodes inspect|
|81|Node registration works through the coordinator.|PASS|S/operations, C/api|Three live registrations and duplicate rejection|
|82|Node credentials remain protected.|PASS|L/args, S/operations|Only coordinator-side path sent. Node bearer stays outside CLI|
|83|Node draining works.|PASS|C/recovery_api|Live drain on active node|
|84|Drain progress is accurately reported.|PASS|C/recovery_api|Blocked count under real quota restriction and later safe status|
|85|Drain cancellation works where supported.|PASS|C/recovery_api|Cancel returns ACTIVE before second drain|
|86|Unsafe retirement is rejected.|PASS|C/recovery_api|Active and blocked retirement attempts rejected|
|87|Safe retirement requires explicit authorization.|PASS|L/main, C/recovery_api|No confirmation refused, confirmed safe transition returns RETIRED|
|88|Repair-job listing works.|PASS|S/operations|Completed jobs filtered by generation in demo|
|89|Repair-job inspection works.|PASS|C/recovery_api|Single job lookup verifies source and replacement node IDs|
|90|Recovery evaluation uses authoritative APIs.|PASS|C/recovery_api|Explicit generation evaluation and protection read|
|91|Transfer listing works.|PASS|S/operations|User upload history after restart|
|92|Transfer inspection works.|PASS|S/operations|ID lookup equals page record|
|93|Internal repair owners are not misrepresented as user transfers.|PASS|C/metadata|Repair owners excluded, only known user targets observed|
|94|Existing recovery behavior remains intact.|PASS|C/recovery_api|Historical native and Docker recovery suite and distributed_cluster tests|
|95|Root help works.|PASS|L/args|help_and_completions root|
|96|Subcommand help works.|PASS|L/args|help_and_completions nodes register and download|
|97|Version output works.|PASS|L/args|help_and_completions version|
|98|Human-readable output is consistent.|PASS|L/output|Plain key/value tables and output_and_injection|
|99|JSON output is valid and stable.|PASS|L/output|All CLI demo operations parsed as JSON|
|100|Diagnostics do not corrupt stdout JSON.|PASS|L/output|Demo checks stderr, negative tests check empty stdout|
|101|Quiet mode works.|PASS|L/output|output_and_injection checks quiet stdout|
|102|No-color mode works.|PASS|L/output|Plain output with no ANSI in redirected mode|
|103|Redirected output is handled correctly.|PASS|L/output|Terminal gating and captured process streams|
|104|Exit codes are documented and tested.|PASS|L/output|commands.md, demos and TLS suite exercise 0 through 8 and 130|
|105|Terminal control-character injection is addressed.|PASS|L/output|Escape sequence fixture and remote_basename_policy|
|106|Shell completions are generated.|PASS|L/main|Four required shells generated in help_and_completions|
|107|Doctor diagnostics are non-destructive.|PASS|L/main|doctor uses only health, readiness and cluster reads|
|108|Progress does not falsely represent server-side commitment.|PASS|S/streaming|Separate AwaitingCommit stage, lost and invalid acknowledgment tests|
|109|Native secure CLI demonstration passes.|PASS|deploy/demo.py|Native CLI run recorded in N|
|110|Docker secure CLI demonstration passes.|PASS|deploy/demo.py|Compose CLI run recorded in N|
|111|Actual uploaded and downloaded bytes match.|PASS|deploy/cli_roundtrip.py|Binary filecmp with shallow disabled and direct byte checks|
|112|CLI retrieval during node outage succeeds.|PASS|deploy/demo.py|Real owner stopped before verified download|
|113|Automatic repair can be monitored through the CLI.|PASS|deploy/demo.py|Replacement job inspected and protection restored|
|114|Coordinator restart preserves client-visible state.|PASS|deploy/demo.py|Coordinator stopped, restarted and file bytes compared|
|115|Scriptable JSON workflow succeeds.|PASS|deploy/cli_roundtrip.py|Checked process exit, parsed identity, download and verification|
|116|Historical workspace tests pass.|PASS|Cargo.toml|109 baseline tests retained in final suite|
|117|New SDK and CLI tests pass.|PASS|S/lib, L/tests/commands.rs|Unit, integration, documentation and TLS subprocess suites|
|118|Formatting and locked compilation pass.|PASS|Cargo.toml|Formatting and locked check in M|
|119|Clippy passes with zero warnings.|PASS|Cargo.toml|All targets with warnings denied|
|120|Debug and release builds pass.|PASS|Cargo.lock|Locked debug and optimized builds|
|121|Dependency advisory review is completed.|PASS|Cargo.lock|RustSec review in M, existing Chrono warning|
|122|Documentation matches actual commands.|PASS|docs/cli/commands.md|Compared against Clap hierarchy, demo and script|
|123|Mermaid diagrams render successfully.|PASS|docs/architecture/client.md|Renderer result in M|
|124|No known unresolved critical or high-severity defect remains.|PASS|S/lib, L/config, S/streaming|Second source review and negative tests, limited to this engineering scope|
|125|No mandatory Phase 8 requirement remains unverified.|PASS|docs/phases/phase-08-report.md|Rows 1 through 124, local checks only. Hosted Phase 8 pending publication|
|126|Phase 9 has not started.|PASS|docs/roadmap.md|Git inventory contains no Web UI implementation|

## P. Final audit findings

- An empty PEM bundle could produce an empty trust store. Require exactly one parsed certificate and test malformed trust input.
- Path checks alone left a parent-substitution window. Walk directories with no-follow descriptors and retain the selected directory across publication. The race test swaps in a link during transfer.
- The original inspect handling required COMMITTED even for legitimate deleted metadata. Inspection now accepts a tombstone and downloads refuse it. Both cluster scenarios cover this distinction.
- UTF-8 header ambiguity and missing attempt lookup were resolved through additive coordinator contracts. Duplicate or malformed header tests and an actual replacement job cover them.
- The first capacity test reused an existing name and hit a name conflict. A unique name now isolates RF failure. The live scenario checks the capacity error category.
- One exploratory native run emitted a SQLx row-not-found diagnostic while the cluster was changing state. The run still passed all byte and retirement checks. This diagnostic did not recur in the final native run. Its exact cause was not established. Treat it as a follow-up observation if it recurs.

## Q. Remaining limitations

One trusted coordinator sees plaintext and has no high availability. Physical garbage collection is disabled. Repair needs an authentic surviving source, keys and eligible capacity. Losing the cluster key prevents recovery. An admin bearer confers broad access. Local permissions do not protect against root or user compromise. No resumable transfers, snapshots or automatic mutation retries are provided. The Linux client needs procfs and a trusted writable destination directory. SIGKILL can leave temporary files. The demonstrations share one host and disk failure domain. Hosted Phase 8 CI has not run on these uncommitted changes. Chrono remains unmaintained. No independent security certification or performance benchmark is claimed.

## R. Repository inventory

The workspace and lockfile include two new crates. Shared recovery types are in P/recovery. Coordinator changes are in C/api, C/recovery_api and its manifest. CI, ignore rules, deployment helpers, README, SECURITY, architecture, API, testing, development, deployment and roadmap documentation changed. Added ADR 0018, CLI reference, diagrams and this report.

## S. Git status

Main remains at `2aa4f7882eb9f08299570cdd66758cafdc5000e7`, equal to the fetched origin/main. No changes staged, committed or pushed. 25 modified files and 18 new files are left for review.

```text
M  .github/workflows/ci.yml
M  .gitignore
M  Cargo.lock
M  Cargo.toml
M  README.md
M  SECURITY.md
M  crates/meshdrive-coordinator/Cargo.toml
M  crates/meshdrive-coordinator/src/api.rs
M  crates/meshdrive-coordinator/src/recovery_api.rs
M  crates/meshdrive-protocol/Cargo.toml
M  crates/meshdrive-protocol/src/lib.rs
M  deploy/demo.py
M  docs/api/client-api.md
M  docs/architecture/download-pipeline.md
M  docs/architecture/overview.md
M  docs/architecture/recovery-repair.md
M  docs/architecture/upload-pipeline.md
M  docs/deployment/deployment-model.md
M  docs/development/environment.md
M  docs/development/repository-structure.md
M  docs/index.md
M  docs/interfaces/cli-design.md
M  docs/roadmap.md
M  docs/security/secure-cluster.md
M  docs/testing/test-strategy.md
?? crates/meshdrive-cli/Cargo.toml
?? crates/meshdrive-cli/src/args.rs
?? crates/meshdrive-cli/src/config.rs
?? crates/meshdrive-cli/src/main.rs
?? crates/meshdrive-cli/src/output.rs
?? crates/meshdrive-cli/tests/commands.rs
?? crates/meshdrive-client/Cargo.toml
?? crates/meshdrive-client/src/lib.rs
?? crates/meshdrive-client/src/operations.rs
?? crates/meshdrive-client/src/streaming.rs
?? crates/meshdrive-protocol/src/recovery.rs
?? deploy/cli_roundtrip.py
?? deploy/test_cli.py
?? docs/adr/0018-client.md
?? docs/architecture/client.md
?? docs/cli/api.md
?? docs/cli/commands.md
?? docs/phases/phase-08-report.md
```

## T. Phase 9 readiness

**READY FOR PHASE 9.** All 126 criteria passed the local review, including authentic distributed execution, protected publication and recovery monitoring. Hosted verification of this change awaits publication. Phase 9 remains untouched.
