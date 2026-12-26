# Phase 6 engineering report

## A. Executive summary

Phase 6 is complete locally. Secure remote clusters use authenticated encrypted generations and TLS 1.3. Explicit development clusters retain the historical encoding. The final workspace run passed 99 tests. The review covered source, deployment and actual transfers. It provides engineering evidence within the stated threat model.

## B. Initial audit and baseline

The checkout was clean on main at `be96b251fb8a7b58ffd728b5f79d1d3ae96ab272`, matching origin/main. The Phase 5 report recorded 89 tests, 82 acceptance checks and 36 diagrams. [GitHub Actions for that commit](https://github.com/muneeb-anjum0/meshDrive/actions/runs/51984045797) completed successfully. No hosted run exists for this uncommitted work.

The unchanged local baseline reproduced 89 passes, formatting, check, strict Clippy, both builds, both examples, diff check, native RF1 and native and Docker RF2. The old daemons authenticated requests but exposed bearer credentials and MDDEV01 over HTTP. The physical digest could not independently authenticate a generation.

The older lock failure occurred during immediate reacquisition. Phase 5 already explicitly unlocks on drop, addressing the possibility of an inherited descriptor holding a lock across subprocess creation. Release in the direct lock test is synchronous. The three singleton and HTTP tests passed ten additional consecutive runs, including the subprocess contender. No present synchronization or lock defect reproduced. Historical causality remains uncertain. No retry or sleep was added to the test.

## C. Threat model

Protect chunk contents against passive storage inspection, active substitution and hostile network traffic. Trust the coordinator, SQLite, the operator, the host and the CA. Nodes can withhold bytes or lie about durability. Verify every read independently of receipts. Traffic patterns, equality, identifiers, size and coordinator metadata remain observable. See [trust boundaries](../security/secure-cluster.md).

## D. Cryptographic design

[ADR 0016](../adr/0016-authenticated-storage.md) records the rationale. [RustCrypto](https://docs.rs/chacha20poly1305/0.11.0/chacha20poly1305/) XChaCha20-Poly1305 takes a dedicated 256-bit key and fresh 192-bit OS random nonce per new seal. MDCH uses u16 version 1 and algorithm 1, nonce, u32 plaintext length, ciphertext and 16-byte tag. Integers are little-endian. AAD concatenates the eight-byte prefix, logical and generation UUID bytes, BLAKE3 plaintext digest and expected length. The [offset table](../architecture/storage-format.md) specifies the exact representation. Reject unknown formats, wrong lengths, tag failure or content mismatch before releasing the chunk. The independent fixture uses draft-irtf-cfrg-xchacha Appendix A.1 as carried in RustCrypto 0.11.0 tests and compares ciphertext plus tag.

## E. Key management

`init-key` syncs and publishes 32 random bytes without replacement. Startup reads the checked descriptor and compares the BLAKE3 key ID against cluster policy. No startup path creates a data key. Private files require service ownership, one link and 0400 or 0600. Keep an offline protected key backup apart from consistent metadata and node snapshots. The native test removed access to the original key, rejected missing and unrelated keys, restored the backup and retrieved the same bytes. There is no online rotation. See the [restore procedure](../security/secure-cluster.md#compatibility-and-recovery).

## F. Transport security

[Tokio Rustls](https://docs.rs/tokio-rustls/0.26.6/tokio_rustls/) serves TLS 1.3 with bounded pending handshakes. Reqwest uses a configured private root, endpoint verification, no proxy and no redirects. The client verifies the coordinator IP. The coordinator verifies node SAN and UUID. Separate bearer credentials authenticate callers without mTLS. Nodes keep verifier files. Tests exercised untrusted chains, invalid dates, wrong SAN, client-only EKU, stalled negotiation, HTTP, redirects, wrong token and wrong UUID.

## G. Distributed integration

The claim owner seals before placement. Reservations and node quota use N + 52 bytes per copy. Parallel PUTs share one envelope. Deduplication authenticates existing bytes and compares input before reuse or extension. Evidence must meet the requested RF inside the manifest transaction. Unresolved writes remain charged. Reads verify owner, bounded length, physical digest, AEAD and content. The service also checks against the manifest before streaming, trading repeated authentication for independent validation. Whole-file mismatch withholds the final frame. Discard partial downloads.

## H. Compatibility and migration

Only migration 0005 was added. It keeps historical checks as legacy markers and adds immutable authoritative format and cluster key identity. Old data remains plaintext. Separate development and encrypted namespaces prevent accidental interpretation. Phase 3 local and Phase 4 RF1 fixtures passed. A separate process experiment wrote a real Phase 5 RF2 store with the baseline binary, then reopened those exact directories with Phase 6 in development mode. Three generations and six placements survived restart, deduplication and outage recovery. A second experiment exported a 1,204,567-byte file between separate legacy and secure Compose clusters and checked both originals and restored bytes with two verified target replicas. This moves content only.

## I. Implementation matrix

Paths below use crate-relative source names. Evidence labels recur in section M.

| Area | Baseline | Change and resulting behavior | Evidence |
|---|---|---|---|
| Coordinator crypto | Plaintext | crypto.rs seals and authenticates MDCH | Vectors, mutations, property test |
| Provisioning | No data key | main.rs, crypto.rs and protocol/tls.rs enforce explicit creation and protected reads | key_management and native restart |
| Metadata | Plaintext constraint | 0005_encrypted_clusters.sql and metadata.rs bind format and key | Historical reopen and mode rejection |
| Placement | Re-encoding possible | services.rs and replication.rs reuse authenticated bytes | RF3 physical inspection |
| Transport | HTTP | cluster.rs, both startup.rs files and protocol/tls.rs enforce TLS in secure mode | Certificate and proxy tests |
| Node | Development root | node startup.rs and capacity.rs select and charge correct namespace | Quota tests and physical inspection |
| Operations | Development demos | deploy/demo.py and compose.yaml provision separate services | Five demo invocations |
| CI | Historical regression | ci.yml adds security, advisory, legacy and rendering checks | Local commands and YAML parse |

## J. Dependency and security review

Cargo.lock resolves chacha20poly1305 0.11.0 with alloc and zeroize, zeroize 1.9.2, getrandom 0.4.4 for OS randomness, tempfile 3.27.0 for staged creation and rustix 1.1.6 for descriptor flags and UID. tokio-rustls 0.26.6 uses rustls 0.23.48 and ring 0.17.14. The server explicitly restricts protocol versions and the client sets a TLS 1.3 floor. Proptest 1.12.0 is test-only. SQLx uses SQLite, Tokio, migrations and macros. The native SQLite build and macro chain changed with the SQLx update.

The initial 306-package scan reported [libsqlite3-sys](https://rustsec.org/advisories/RUSTSEC-2026-0459), [RSA](https://rustsec.org/advisories/RUSTSEC-2023-0071), a yanked Serde and Chrono maintenance risk. SQLx 0.9.1 resolves libsqlite3-sys 0.40.0 and removes the unused RSA lock entry. Serde resolves to 1.0.230. The final cargo-audit 0.23.0 run loaded 1,691 advisories, scanned 278 packages and reported zero vulnerabilities and one warning. [Chrono 0.4.45 is unmaintained](https://rustsec.org/advisories/RUSTSEC-2026-0543). No fixed upgrade was listed. Track replacement separately. No advisory suppression was added. Scanning cannot detect unpublished defects.

## K. Verification evidence

All commands ran from the repository root with Rust 1.100.1. The local advisory tool was installed in an isolated temporary prefix. The renderer used the installed Edge Chromium binary and local Mermaid 11.12.0 bundle. CI uses Chrome. The workflow parsed locally and retains read-only contents permission.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Passed |
| `cargo check --workspace --locked` | Passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed, zero warnings |
| `cargo test --workspace --locked` | 99 passed, 0 failed, 0 ignored, including 23 distributed tests |
| `cargo test --locked -p meshdrive-coordinator crypto::tests` | 5 passed, already included above |
| `cargo build --workspace --locked` | Passed |
| `cargo build --workspace --release --locked` | Passed |
| `cargo run -p meshdrive-storage --example local_demo --locked` | Four logical entries, three physical, reconstruction verified |
| `cargo run -p meshdrive-coordinator --example coordinator_demo --locked` | Restart and shared content after logical delete verified |
| `git diff --check` | Passed |
| `python3 deploy/demo.py --rf1` | Passed, offline duplicate rejected with 503 |
| `python3 deploy/demo.py --legacy` and `python3 deploy/demo.py --legacy --docker` | Passed, restart and outage verified |
| `python3 deploy/demo.py` and `python3 deploy/demo.py --docker` | Passed, section L |
| `cargo audit` | Completed with one maintenance warning |
| `python3 deploy/render_mermaid.py /opt/microsoft/msedge/msedge /opt/antigravity-ide/resources/app/node_modules/mermaid/dist/mermaid.min.js` | 45 of 45 rendered to SVG |

## L. Secure distributed demonstration

Each run started one coordinator and three actual nodes, as separate native processes or Compose containers. SQLite confirmed six placements for three generations across the three IDs at RF2. Random input was 9,437,184 bytes. Two 4 MiB chunks and one 1 MiB chunk plus 52 bytes per copy consumed 18,874,680 reservation bytes. The inspection read every .mchk file, checked the prefix, algorithm, length and paired byte equality, and compared downloads with the source. Absence of a plaintext sample alone would not establish confidentiality.

| Run | Source SHA-256 after byte comparison |
|---|---|
| Native | `bbd2fb31956a80d8763f258e76993be827e32709407f0ea09b508549d6af87dd` |
| Docker | `e9d6ec7920a4af0c4b503e6e9ef79c56c0a414e2a19c3215fbc313e446fad2c3` |

Both runs refused HTTP, repeated the upload without another copy, restarted all services, stopped an owner and reconstructed exact bytes. A new RF3 request with two eligible nodes returned 507. After recovery a damaged replica could not prevent retrieval. Empty content round-tripped. Two concurrent identical 64 KiB uploads and a subsequent RF3 extension left one generation and three identical copies. Native startup additionally exercised missing, incorrect and restored keys.

Docker inspection covered the four service UIDs, mounts, environments, port exposure and read-only roots. The master key was confined to the coordinator mount. The CA signing key remained outside the mounts. A separate temporary two-cluster exercise checked generated secret byte patterns against Compose configuration, service logs, metadata files, saved coordinator and node images and exported root filesystems. The first image export used an unsupported bare ID. The rerun used image tags and passed. This complements review of the scratch Dockerfile and isolated build contexts. It cannot establish absence of every encoded representation.

## M. Acceptance matrix

Each row references executed checks from K and L or an explicit inspection. File names are relative to the crates identified in I. Distributed fixtures live in `meshdrive-coordinator/tests/distributed_cluster.rs`. “Mutation” denotes `authenticated_context_and_all_envelope_bytes`. “Forged descriptor” denotes `encrypted_outer_digest_cannot_replace_aead_or_enable_plaintext`. “TLS policy” denotes `secure_tls_certificate_policy_and_handshake_limits`. Limitations in O apply throughout.

| # | Criterion | Result | Files and evidence |
|---|---|---|---|
| 1 | Established authenticated encryption is implemented. | PASS | crypto.rs, Cargo.lock · Appendix A.1 expected ciphertext and tag matched RustCrypto. Inspected library calls and key width. |
| 2 | XChaCha20-Poly1305 uses 256-bit keys. | PASS | crypto.rs, Cargo.lock · Appendix A.1 expected ciphertext and tag matched RustCrypto. Inspected library calls and key width. |
| 3 | Fresh encryption uses cryptographically random 192-bit nonces. | PASS | crypto.rs · Mutation compared two independent nonces. Reviewed OS fill of 24 bytes. Random uniqueness is probabilistic. |
| 4 | Authentication tags are validated. | PASS | crypto.rs · Mutation flipped each byte individually and rejected every altered envelope. |
| 5 | Known-answer tests pass. | PASS | crypto.rs, Cargo.lock · Appendix A.1 expected ciphertext and tag matched RustCrypto. Inspected library calls and key width. |
| 6 | Wrong-key decryption fails. | PASS | crypto.rs · Mutation opened the same envelope with a second key and failed. |
| 7 | Ciphertext tampering fails authentication. | PASS | crypto.rs · Mutation flipped each byte individually and rejected every altered envelope. |
| 8 | Nonce tampering fails authentication. | PASS | crypto.rs · Mutation flipped each byte individually and rejected every altered envelope. |
| 9 | Tag tampering fails authentication. | PASS | crypto.rs · Mutation flipped each byte individually and rejected every altered envelope. |
| 10 | Associated-data tampering fails authentication. | PASS | crypto.rs · Mutation changed each trusted context field independently, including an out-of-range length. |
| 11 | No unauthenticated plaintext is released. | PASS | replication.rs, services.rs · Forged descriptor rejected both copies, including a valid envelope from another generation. No successful read. |
| 12 | No custom cryptographic primitive is introduced. | PASS | crypto.rs, Cargo.lock · Appendix A.1 expected ciphertext and tag matched RustCrypto. Inspected library calls and key width. |
| 13 | Encrypted payloads use a documented versioned format. | PASS | crypto.rs, storage-format.md · Both demos parsed MDCH version and algorithm 1 on disk. |
| 14 | Unsupported versions are rejected. | PASS | crypto.rs · Mutation flipped each byte individually and rejected every altered envelope. |
| 15 | Unsupported algorithms are rejected. | PASS | crypto.rs · Mutation flipped each byte individually and rejected every altered envelope. |
| 16 | Malformed envelopes are rejected safely. | PASS | crypto.rs · All truncations, trailing byte, arbitrary_bytes_do_not_parse, configured-size round trip and u64 maximum rejection. Finite sampling. |
| 17 | Payload length arithmetic is checked. | PASS | crypto.rs · All truncations, trailing byte, arbitrary_bytes_do_not_parse, configured-size round trip and u64 maximum rejection. Finite sampling. |
| 18 | Chunk identity is authenticated. | PASS | crypto.rs · Mutation changed each trusted context field independently, including an out-of-range length. |
| 19 | Generation identity is authenticated. | PASS | crypto.rs · Mutation changed each trusted context field independently, including an out-of-range length. |
| 20 | Plaintext digest is authenticated. | PASS | crypto.rs · Mutation changed each trusted context field independently, including an out-of-range length. |
| 21 | Plaintext length is authenticated. | PASS | crypto.rs · Mutation changed each trusted context field independently, including an out-of-range length. |
| 22 | Generation substitution is rejected. | PASS | replication.rs, services.rs · Forged descriptor rejected both copies, including a valid envelope from another generation. No successful read. |
| 23 | Encryption keys use operating-system randomness. | PASS | crypto.rs, tls.rs · key_management exercised OS generation, duplicate creation, mode, length, invalid bytes, directory and symlink rejection. |
| 24 | Key provisioning prevents accidental overwrite. | PASS | crypto.rs, tls.rs · key_management exercised OS generation, duplicate creation, mode, length, invalid bytes, directory and symlink rejection. |
| 25 | Key files have restrictive permissions. | PASS | crypto.rs, tls.rs · key_management exercised OS generation, duplicate creation, mode, length, invalid bytes, directory and symlink rejection. |
| 26 | Invalid key files are rejected. | PASS | crypto.rs, tls.rs · key_management exercised OS generation, duplicate creation, mode, length, invalid bytes, directory and symlink rejection. |
| 27 | Missing keys prevent encrypted startup. | PASS | startup.rs, metadata.rs, demo.py · Native process exited unsuccessfully twice, then recovered with the original backup. |
| 28 | Incorrect keys prevent encrypted startup. | PASS | startup.rs, metadata.rs, demo.py · Native process exited unsuccessfully twice, then recovered with the original backup. |
| 29 | Existing encrypted clusters cannot silently regenerate keys. | PASS | startup.rs, metadata.rs, demo.py · Native process exited unsuccessfully twice, then recovered with the original backup. |
| 30 | Raw keys are not stored in SQLite. | PASS | metadata.rs, .gitignore, deploy/Dockerfile · Secret pattern review in L and Git inventory in Q. Reviewed key ID binding and logging. |
| 31 | Raw keys are not logged. | PASS | metadata.rs, .gitignore, deploy/Dockerfile · Secret pattern review in L and Git inventory in Q. Reviewed key ID binding and logging. |
| 32 | Secret-bearing types avoid accidental exposure. | PASS | core/config.rs, auth.rs, crypto.rs · secret_string_redacts_debug_and_display, key_management and coordinator_rejects_public_or_aliased_secrets. |
| 33 | Key backup restoration is verified. | PASS | startup.rs, metadata.rs, demo.py · Native process exited unsuccessfully twice, then recovered with the original backup. |
| 34 | Encryption keys remain unavailable to storage nodes. | PASS | compose.yaml, demo.py · Inspected separate service mounts, key locations and environment. Native UID isolation is operational. |
| 35 | Encryption occurs before remote publication. | PASS | services.rs, replication.rs, demo.py · Six physical copies had valid headers and identical pairs. Damaged copy rejected during verified retrieval. |
| 36 | All replicas share canonical encrypted bytes. | PASS | services.rs, replication.rs, demo.py · Six physical copies had valid headers and identical pairs. Damaged copy rejected during verified retrieval. |
| 37 | Physical payload digests remain valid. | PASS | services.rs, replication.rs, demo.py · Six physical copies had valid headers and identical pairs. Damaged copy rejected during verified retrieval. |
| 38 | Existing replication requirements remain enforced. | PASS | metadata.rs, replication.rs · partial_publication_requires_replacement_or_fails_without_manifest and RF3 outage rejection. |
| 39 | Encrypted deduplication works. | PASS | services.rs, demo.py · Compared bytes and unchanged placement sets before and after four-service restart. |
| 40 | Concurrent deduplication preserves canonical generations. | PASS | services.rs, replication.rs · Concurrent 64 KiB duplicate uploads followed by RF3 yielded one generation and three byte-identical files. |
| 41 | Replica extension copies existing canonical ciphertext. | PASS | services.rs, replication.rs · Concurrent 64 KiB duplicate uploads followed by RF3 yielded one generation and three byte-identical files. |
| 42 | Immutable generations are not overwritten. | PASS | storage/store.rs, metadata.rs · Concurrent conflicting writes preserved winner. Forged descriptor fixture first verified immutable trigger. |
| 43 | Reservations use encrypted payload size. | PASS | replication.rs, node/capacity.rs · Reservation sum matched actual envelope lengths. 56-byte capacity rejected a 57-byte envelope. Concurrent quota and restart test passed. |
| 44 | Node quotas account for encrypted payload size. | PASS | replication.rs, node/capacity.rs · Reservation sum matched actual envelope lengths. 56-byte capacity rejected a 57-byte envelope. Concurrent quota and restart test passed. |
| 45 | Encrypted uploads survive restart. | PASS | services.rs, demo.py · Compared bytes and unchanged placement sets before and after four-service restart. |
| 46 | Encrypted downloads reconstruct exact bytes. | PASS | services.rs, demo.py · Compared bytes and unchanged placement sets before and after four-service restart. |
| 47 | Corrupt replicas trigger safe fallback. | PASS | replication.rs, demo.py · Stopped a real owner and separately changed stored tag. Verified full reconstruction in each scenario. |
| 48 | Single-node outage retrieval succeeds. | PASS | replication.rs, demo.py · Stopped a real owner and separately changed stored tag. Verified full reconstruction in each scenario. |
| 49 | Whole-file integrity remains verified. | PASS | services.rs · corrupt_file_digest_cannot_yield_the_last_content_length_frame and exact secure downloads. |
| 50 | Failed encryption cannot commit a successful upload. | PASS | crypto.rs, services.rs · Seal rejected inconsistent input. Reviewed error propagation before publication and fault_injection_before_commit_never_exposes_partial_file. No forced OS RNG outage. |
| 51 | Secure-mode transport uses validated TLS. | PASS | protocol/tls.rs, cluster.rs · TLS policy and both secure demos negotiated HTTPS and rejected HTTP. |
| 52 | Untrusted certificates are rejected. | PASS | cluster.rs, distributed_cluster.rs · TLS policy rejected foreign root, SAN mismatch, expired leaf and inappropriate EKU. |
| 53 | Hostname mismatches are rejected. | PASS | cluster.rs, distributed_cluster.rs · TLS policy rejected foreign root, SAN mismatch, expired leaf and inappropriate EKU. |
| 54 | Expired certificates are rejected. | PASS | cluster.rs, distributed_cluster.rs · TLS policy rejected foreign root, SAN mismatch, expired leaf and inappropriate EKU. |
| 55 | Insecure plaintext transport is rejected in secure mode. | PASS | protocol/tls.rs, cluster.rs · TLS policy and both secure demos negotiated HTTPS and rejected HTTP. |
| 56 | Node authentication remains enforced. | PASS | cluster.rs, node/auth.rs · TLS policy rejected bad token, mismatched node UUID and redirect. |
| 57 | Node identity binding remains enforced. | PASS | cluster.rs, node/auth.rs · TLS policy rejected bad token, mismatched node UUID and redirect. |
| 58 | Coordinator authentication remains enforced. | PASS | auth.rs, api.rs · auth_and_health_boundaries, secure_start_rejects_short_admin_credentials and secure API calls. |
| 59 | Redirect protection remains intact. | PASS | cluster.rs, node/auth.rs · TLS policy rejected bad token, mismatched node UUID and redirect. |
| 60 | Endpoint validation remains intact. | PASS | cluster.rs · endpoint_validation_prevents_ssrf_and_embedded_credentials. Docker DNS requires trusted administration. |
| 61 | Authentication credentials remain separate from encryption keys. | PASS | auth.rs, tls.rs, demo.py · Reviewed independent generation and checked private key modes and per-service mounts. Short admin token rejected. |
| 62 | TLS secrets are protected appropriately. | PASS | auth.rs, tls.rs, demo.py · Reviewed independent generation and checked private key modes and per-service mounts. Short admin token rejected. |
| 63 | Legacy plaintext format remains explicitly distinguishable. | PASS | crypto.rs, node/startup.rs · Forged descriptor rejected legacy bytes. Both namespace demos verified distinct file suffixes and no local fallback. |
| 64 | Secure mode rejects unauthorized plaintext payloads. | PASS | crypto.rs, node/startup.rs · Forged descriptor rejected legacy bytes. Both namespace demos verified distinct file suffixes and no local fallback. |
| 65 | Secure mode never silently falls back to plaintext. | PASS | crypto.rs, node/startup.rs · Forged descriptor rejected legacy bytes. Both namespace demos verified distinct file suffixes and no local fallback. |
| 66 | Historical data remains accessible through supported compatibility procedures. | PASS | metadata.rs, 0005_encrypted_clusters.sql · Phase 3 and 4 fixtures, Phase 5 binary reopen, RF1 and RF2 demos and transfer drill in H. |
| 67 | Existing migrations remain unchanged. | PASS | coordinator/migrations · Compared Git inventory against baseline. No historical SQL changes. Upgrade fixtures succeeded. |
| 68 | New migrations preserve authoritative metadata. | PASS | metadata.rs, 0005_encrypted_clusters.sql · Phase 3 and 4 fixtures, Phase 5 binary reopen, RF1 and RF2 demos and transfer drill in H. |
| 69 | Existing RF1 and RF2 requirements remain accurate. | PASS | metadata.rs, 0005_encrypted_clusters.sql · Phase 3 and 4 fixtures, Phase 5 binary reopen, RF1 and RF2 demos and transfer drill in H. |
| 70 | Security-mode configuration is validated. | PASS | config.rs, startup.rs · plaintext_cluster_refuses_secure_reinterpretation_and_remains_readable and inverse mode test in forged descriptor. |
| 71 | Incorrect security-mode startup fails safely. | PASS | config.rs, startup.rs · plaintext_cluster_refuses_secure_reinterpretation_and_remains_readable and inverse mode test in forged descriptor. |
| 72 | Cancellation preserves generation ownership. | PASS | replication.rs, metadata.rs · encrypted_lost_receipt_and_cancelled_publication, stale claim test and fenced poll across restart. |
| 73 | Uncertain writes retain conservative capacity accounting. | PASS | replication.rs, metadata.rs · encrypted_lost_receipt_and_cancelled_publication, stale claim test and fenced poll across restart. |
| 74 | Partial replication cannot commit prematurely. | PASS | metadata.rs, replication.rs · partial_publication_requires_replacement_or_fails_without_manifest and RF3 outage rejection. |
| 75 | Shutdown preserves authoritative operation ownership. | PASS | startup.rs, lock.rs · Shutdown drain and cancelled driver tests, retained pool lock test and repeated singleton suite in B. |
| 76 | Singleton ownership remains safe. | PASS | startup.rs, lock.rs · Shutdown drain and cancelled driver tests, retained pool lock test and repeated singleton suite in B. |
| 77 | Request and response sizes remain bounded. | PASS | api.rs, cluster.rs, tls.rs · Oversized request test, fallback_rejects_invalid_responses_and_times_out and TLS handshake timeout. |
| 78 | Malformed payloads cannot cause unbounded allocation. | PASS | crypto.rs · All truncations, trailing byte, arbitrary_bytes_do_not_parse, configured-size round trip and u64 maximum rejection. Finite sampling. |
| 79 | Cryptographic failures produce meaningful safe errors. | PASS | replication.rs, services.rs · Forged descriptor reported two authentication failures and two corrupt cluster copies without plaintext. |
| 80 | No unsafe physical deletion is introduced. | PASS | services.rs, storage/store.rs · Logical delete example preserved shared bytes. Reviewed diff for new physical removal paths. |
| 81 | Native secure RF2 demonstration passes. | PASS | deploy/demo.py, compose.yaml · Native and Docker commands in K passed physical checks in L on a shared host. |
| 82 | Docker secure RF2 demonstration passes. | PASS | deploy/demo.py, compose.yaml · Native and Docker commands in K passed physical checks in L on a shared host. |
| 83 | Physical encrypted payloads are inspected. | PASS | deploy/demo.py, compose.yaml · Native and Docker commands in K passed physical checks in L on a shared host. |
| 84 | Node containers do not receive encryption keys. | PASS | compose.yaml, demo.py · Inspected separate service mounts, key locations and environment. Native UID isolation is operational. |
| 85 | Secret material is excluded from Git and image layers. | PASS | metadata.rs, .gitignore, deploy/Dockerfile · Secret pattern review in L and Git inventory in Q. Reviewed key ID binding and logging. |
| 86 | Historical regression tests pass. | PASS | crates tests · Baseline 89 and final 99 passed, including TLS, encryption, lifecycle and historical fixtures. |
| 87 | New security tests pass. | PASS | crates tests · Baseline 89 and final 99 passed, including TLS, encryption, lifecycle and historical fixtures. |
| 88 | Formatting passes. | PASS | Cargo.lock, ci.yml, deploy/demo.py · fmt passed locally using K commands. |
| 89 | Locked compilation passes. | PASS | Cargo.lock, ci.yml, deploy/demo.py · check passed locally using K commands. |
| 90 | Clippy passes with zero warnings. | PASS | Cargo.lock, ci.yml, deploy/demo.py · strict Clippy passed locally using K commands. |
| 91 | Debug build passes. | PASS | Cargo.lock, ci.yml, deploy/demo.py · debug build passed locally using K commands. |
| 92 | Release build passes. | PASS | Cargo.lock, ci.yml, deploy/demo.py · release build passed locally using K commands. |
| 93 | Historical demonstrations pass. | PASS | Cargo.lock, ci.yml, deploy/demo.py · both Rust examples, RF1 and legacy RF2 passed locally using K commands. |
| 94 | Dependency-advisory review is completed. | PASS | Cargo.lock · Repeated RustSec scan in J. One maintenance warning remains. |
| 95 | Documentation accurately describes the threat model. | PASS | secure-cluster.md, ADR 0016 · Compared documented boundaries with service mounts, credential exchange, metadata, outage and recovery behavior. |
| 96 | Mermaid diagrams render successfully. | PASS | deploy/render_mermaid.py · 45 SVG renders succeeded across README and docs. |
| 97 | Security limitations are documented honestly. | PASS | secure-cluster.md, ADR 0016 · Compared documented boundaries with service mounts, credential exchange, metadata, outage and recovery behavior. |
| 98 | No known unresolved critical or high-severity defect remains. | PASS | Workspace, sections I through N · Reviewed source, execution logs, migration and adversarial results against scope. No known high or critical defect or outstanding mandatory check. See O. |
| 99 | No mandatory Phase 6 requirement remains unverified. | PASS | Workspace, sections I through N · Reviewed source, execution logs, migration and adversarial results against scope. No known high or critical defect or outstanding mandatory check. See O. |
| 100 | Phase 7 has not been started. | PASS | Git inventory Q · Reviewed changed files and roadmap. No repair or Phase 7 work introduced. |

## N. Final security audit findings

- The original dependency graph included an affected SQLite binding and an unused vulnerable RSA package. Corrected the dependency chain and reran migration, durability and advisory checks.
- Authentication failures were rejected but initially grouped with unknown observations. File verification now reports `authentication_failed`. Cluster summaries include those observations in corrupt totals and reads deprioritize them. The forged-descriptor regression exercises both counters.
- Generic printable credentials could accept short secrets in secure mode. Enforce a 64-character hexadecimal representation for secure admin and outbound tokens. The short-admin regression and the valid and wrong bearer TLS tests cover this boundary. Format alone cannot prove randomness.
- A physical digest check alone cannot establish authentic origin. The isolated adversarial test first checks the descriptor trigger, then bypasses that trigger solely in its disposable database to match modified bytes on both owners. It rejects altered headers, nonce, size, ciphertext, tag, generation substitution and development content on retrieval and reuse. A separate valid file remains accessible.
- Rechecked claim fencing, ambiguous receipts, verification before extension, transaction boundaries, startup reconciliation, shutdown ownership and migration policy. The tests exercise cancellation and partial publication. They do not simulate every power-loss interleaving.

## O. Remaining limitations

A trusted single coordinator handles plaintext and remains an availability dependency. Metadata is readable, deduplication leaks equality and a compromised administrator can access keys. Key loss without backup can permanently strand data. There is no automatic key rotation, replica repair or physical garbage collection. Historical data remains plaintext. The lab shares a physical host and disk. Native daemons under one UID share host privileges. Bearer theft allows replay. CA and certificate lifecycle remain operator duties. Chrono needs maintenance follow-up.

Hosted execution of the new CI, independent physical failure domains, forced OS entropy failure, exhaustive fuzzing and external professional security certification were outside the executed checks. This is a self-review. Passing tests do not establish freedom from vulnerabilities.

## P. Repository inventory

Added the coordinator cipher, migration 0005, shared TLS implementation, build-context allowlist, diagram checker, security guide, ADR and this report. Changes span locked dependencies, configuration, credential handling, both daemons, placement and verification, historical fixtures, new distributed tests, deployment, CI and documentation. No prior migration was edited.

## Q. Git status

Branch `main`. Local HEAD and the queried remote main tip both resolved to `be96b251fb8a7b58ffd728b5f79d1d3ae96ab272`. No staged changes, commit or push. The following review inventory uses M for modified and ?? for untracked files.

```text
 M .github/workflows/ci.yml
 M .gitignore
 M Cargo.lock
 M Cargo.toml
 M README.md
 M SECURITY.md
 M crates/meshdrive-coordinator/Cargo.toml
 M crates/meshdrive-coordinator/src/api.rs
 M crates/meshdrive-coordinator/src/auth.rs
 M crates/meshdrive-coordinator/src/cluster.rs
 M crates/meshdrive-coordinator/src/config.rs
 M crates/meshdrive-coordinator/src/lib.rs
 M crates/meshdrive-coordinator/src/main.rs
 M crates/meshdrive-coordinator/src/metadata.rs
 M crates/meshdrive-coordinator/src/replication.rs
 M crates/meshdrive-coordinator/src/services.rs
 M crates/meshdrive-coordinator/src/startup.rs
 M crates/meshdrive-coordinator/tests/concurrency_and_recovery.rs
 M crates/meshdrive-coordinator/tests/distributed_cluster.rs
 M crates/meshdrive-coordinator/tests/migrations_and_integrity.rs
 M crates/meshdrive-core/Cargo.toml
 M crates/meshdrive-core/src/config.rs
 M crates/meshdrive-node/src/api.rs
 M crates/meshdrive-node/src/auth.rs
 M crates/meshdrive-node/src/capacity.rs
 M crates/meshdrive-node/src/config.rs
 M crates/meshdrive-node/src/startup.rs
 M crates/meshdrive-protocol/Cargo.toml
 M crates/meshdrive-protocol/src/api.rs
 M crates/meshdrive-protocol/src/lib.rs
 M deploy/compose.yaml
 M deploy/demo.py
 M docs/api/client-api.md
 M docs/api/node-protocol.md
 M docs/architecture/consistency-durability.md
 M docs/architecture/download-pipeline.md
 M docs/architecture/failure-model.md
 M docs/architecture/invariants.md
 M docs/architecture/metadata-model.md
 M docs/architecture/overview.md
 M docs/architecture/replication-placement.md
 M docs/architecture/storage-format.md
 M docs/architecture/upload-pipeline.md
 M docs/deployment/deployment-model.md
 M docs/development/environment.md
 M docs/development/technology-stack.md
 M docs/index.md
 M docs/roadmap.md
 M docs/security/threat-model.md
 M docs/testing/test-strategy.md
?? crates/meshdrive-coordinator/migrations/0005_encrypted_clusters.sql
?? crates/meshdrive-coordinator/src/crypto.rs
?? crates/meshdrive-protocol/src/tls.rs
?? deploy/.dockerignore
?? deploy/render_mermaid.py
?? docs/adr/0016-authenticated-storage.md
?? docs/phases/phase-06-report.md
?? docs/security/secure-cluster.md
```

## R. Phase 7 readiness

**READY FOR PHASE 7.** The local pipeline, secure process and container runs, authenticated tampering regressions, migration exercises and diagram rendering passed. Review and commit remain with the owner. Phase 7 has not started.
