# Running an encrypted cluster

For the Phase 9.3 private network use the [manual provisioning procedure](../deployment/two-laptops.md). Keep production identities separate from the temporary lab CA. The private IPv4 allowlist requires TLS and excludes Docker names. See [ADR 0020](../adr/0020-private-lan.md).

## Phase 8 implementation

Keep a separate [private CLI profile](../cli/commands.md) per trust domain. Verify the CA before login. Only the public CA certificate and admin bearer are needed by the client. Protect plaintext downloads. Logout leaves server access valid for any other holder of the bearer.

## Trust and exposure

Treat the coordinator process and host, its administrator, SQLite, service configuration, private CA and DNS administration as trusted. Protect backups, parent directories and the Docker socket. A compromised node may return arbitrary bytes, report fictitious capacity, forget a confirmed write or refuse every read. Replication can tolerate an unavailable copy only if another authentic copy survives. A receipt cannot prove future retention.

```mermaid
flowchart LR
  Client -->|TLS and admin bearer| C
  subgraph Trusted
    C[Coordinator sees plaintext] --> DB[(SQLite metadata)]
    K[Data key] --> C
  end
  C -->|TLS and node bearer| N[Untrusted storage]
  N --> Disk[Opaque envelopes]
```

Encryption covers chunk contents. SQLite still reveals names, lengths, plaintext digests, shared chunks and placement. Nodes see generation IDs, lengths, physical digests, timing and access patterns. A known-input comparison or duplicate upload can disclose equality. Traffic analysis, denial of service, malicious administrators, trusted database rollback and replay of an authentic immutable copy are outside this guarantee. There is one coordinator. Protect the host from swap, process inspection and crash dumps. Private file buffers and the data cipher use zeroization, which cannot guarantee erasure across registers, allocator copies, HTTP buffers, TLS libraries or the kernel.

## Provisioning

Build with the locked workspace and run `python3 deploy/demo.py --cluster "$HOME/meshdrive-lab"` from the repository as a regular user. Choose a new private directory outside Git. This starts four containers and enrolls three nodes. The actual files under each service directory are the configuration examples. The generator runs with umask 077. The CA key remains at the lab root, outside all four mounts. Move it to protected offline custody. The lab CA expires in ten days and server certificates in seven. Issue replacements before expiry and restart the affected services. There is no automatic renewal.

For independent provisioning use this coordinator configuration fragment with absolute paths and a private service-owned state directory.

```toml
development_mode = false
storage_mode = "remote_cluster"
master_key_file = "/data/master.key"
node_ca_file = "/data/ca.pem"
default_replication_factor = 2
[tls]
certificate = "/data/server.pem"
private_key = "/data/server.key"
```

1. Create mode 0700 service directories. For a fresh cluster run `meshdrive-coordinator init-key /data/master.key` as the service UID. The OS supplies 32 binary bytes. Creation syncs the temporary file, publishes without replacement and syncs the parent. Never use a passphrase or hex string. Loading checks length and rejects uniform bytes but cannot measure entropy.
2. Generate a distinct server key and serverAuth certificate per service with OpenSSL 3. Follow `ca` and `issue` in [demo.py](../../deploy/demo.py) for the exact P-256 commands. Use a PEM leaf-first chain and unencrypted, protected PKCS#8 PEM key. The SAN must match the requested IP or DNS name. The native lab uses 127.0.0.1 through 127.0.0.4. Compose uses 127.0.0.1 for the client endpoint and node1 through node3 for storage.
3. Install the public CA at clients and as `node_ca_file`. Keep clocks synchronized. Use the same TLS fields on nodes, each with its own identity and `credential_verifier_file`. Private files must be regular, singly linked, owned by the effective UID, mode 0600 or 0400. Final-component symlinks are rejected. Protect ancestor directories separately.
4. Leave the inline admin credential unset. Startup can generate `state/admin.token`. Provision independent 32-byte random values encoded as 64 hex characters for admin and each node. Store node tokens in `state/credentials/<node UUID>` on the coordinator. Each node receives only its lowercase SHA-256 verifier over the ASCII token and its own TLS private key. Register the expected UUID, endpoint, display name and credential path via the [client API](../api/client-api.md). To revoke a leaked token, isolate the service, replace both sides of the credential as applicable and restart. Never put bearer values in URLs or command lines.

```mermaid
flowchart TD
  Init[Explicit init-key] --> File[Private binary file]
  File --> Load{Valid inode and bytes?}
  Load -->|No| Stop[Reject startup]
  Load -->|Yes| ID[BLAKE3 key ID]
  ID --> Policy{New cluster or matching immutable policy?}
  Policy -->|No| Stop
  Policy -->|Yes| Ready[Continue startup]
```

```mermaid
flowchart LR
  CA[Offline CA] -->|Signs| CC[Coordinator SAN]
  CA -->|Signs| NC[Node SAN]
  Client -->|Validate chain and IP| CC
  Coordinator -->|Validate chain and endpoint| NC
  Coordinator -->|Check UUID and bearer exchange| Node
```

TLS 1.3 protects both hops. There is no client certificate requirement. The coordinator disables proxy use, built-in roots and redirects for node requests. Use loopback or explicitly allow Docker single-label endpoints on an isolated network. Verify the destination before enrollment. A CA-authorized impostor for the same host could receive its token. The listener owns at most 32 simultaneous handshakes with five-second timeouts. Public liveness and readiness probes still use TLS. Containers have read-only root filesystems and separate writable service mounts. Native processes running under a common UID share filesystem privileges. Use separate accounts or hosts for real isolation.

## Wire contract

```mermaid
flowchart LR
  Magic[MDCH 4] --> Version[Version 2] --> Algorithm[Algorithm 2] --> Nonce[Nonce 24] --> Length[Length 4] --> Body[Ciphertext N] --> Tag[Tag 16]
```

Labels give byte widths. Both little-endian u16 fields are 1. A random 192-bit nonce and little-endian u32 plaintext size precede the encrypted bytes and Poly1305 tag. Total size is N + 52. Empty files have no chunks. Enforce the configured chunk limit, exact total length, format and trusted length before opening. Reject unknown versions, trailing data and truncation. See the [offset table](../architecture/storage-format.md).

The 76 AAD bytes concatenate the first eight header bytes, raw chunk UUID, raw generation UUID, raw 32-byte plaintext BLAKE3 digest and four little-endian length bytes from authoritative context. The nonce is an AEAD input. Changing any of these inputs invalidates the operation. BLAKE3 over the entire stored envelope provides an independent physical digest.

```mermaid
flowchart LR
  Claim[Own new generation] --> Seal[Seal once]
  Seal --> Reserve[Reserve N plus 52 per destination]
  Reserve -->|Same bytes| A[Node A]
  Reserve -->|Same bytes| B[Node B]
  A --> Gate{Distinct receipts meet RF?}
  B --> Gate
  Gate -->|Yes| Commit[Transactional manifest]
  Gate -->|No| Fail[No successful commit]
```

```mermaid
flowchart TD
  Hit[Digest hit] --> Fetch[Fetch recorded ciphertext]
  Fetch --> Check{Authentic and matches input?}
  Check -->|No valid source| Reject[Fail upload]
  Check -->|Yes| Enough{Enough checked copies?}
  Enough -->|Yes| Reuse[Reuse generation]
  Enough -->|No| Extend[Reserve and copy canonical bytes]
  Extend --> Verify[Recheck receipts before commit]
```

An uncertain publication retains its capacity charge. Never regenerate a nonce to retry publication for an existing generation. A fresh claim after retirement has a different generation ID. Manifest publication and evidence checks share a transaction. Network writes cannot be rolled back by SQLite.

```mermaid
flowchart TD
  Copy[Recorded owner] --> Outer{Identity, size and digest valid?}
  Outer -->|Yes| Auth{AEAD and content valid?}
  Outer -->|No| Next{Owner left?}
  Auth -->|No| Mark[Record AEAD_FAILED] --> Next
  Next -->|Yes| Copy
  Next -->|No| Abort[Abort transfer]
  Auth -->|Yes| Send[Verified chunk subject to final file check]
```

Discard incomplete downloads even after an HTTP success status. Earlier verified chunks can already have streamed. Explicit verification checks all owners. A failed authenticated decode counts separately in file verification and as corrupt in cluster totals. A separate [recovery worker](../architecture/recovery-repair.md) can use a good copy to restore protection elsewhere.

## Compatibility and recovery

```mermaid
flowchart TD
  Config{Explicit development?} -->|Yes| Dev[HTTP and MDDEV01]
  Config -->|No| Secure[TLS and MDCH remote only]
  Dev --> Match{Matches persisted policy?}
  Secure --> Match
  Match -->|No| Stop[Refuse admission]
  Match -->|Yes| Run[Use selected namespace]
```

Migration 0005 assigns old rows the development format. Keep historical local, RF1 and RF2 databases isolated with `development_mode = true` and no TLS or data key. Back up before schema upgrades. To move data, export files on a trusted isolated host, verify complete downloads, upload them to a separately initialized secure cluster and compare restored bytes and required RF. IDs and history are not transferred. Retain originals until independently verified. No automatic conversion, erasure or in-place rotation is performed.

```mermaid
flowchart LR
  Key[Protected original key backup] --> Restart[Restore isolated coordinator]
  DB[Consistent SQLite snapshot] --> Restart
  TLS[Service identities and trust] --> Restart
  Nodes[Corresponding node stores and identities] --> Verify[Verify all files and compare bytes]
  Restart --> Verify
```

Stop writes and services before a cold backup. Preserve state including SQLite WAL, node roots, identities and configuration together. Back up the exact binary data key separately under protected offline access. Rehearse restoration on an isolated network with original ownership, permissions and valid service credentials. Start nodes then coordinator. Check the persisted key identity, verify each file and compare against independent digests before reopening access. A missing or wrong key stops startup. Restore the original key instead of running initialization. Permanent key loss or metadata loss can make every replica useless. After suspected compromise isolate the cluster and migrate to a fresh trust domain. Replacing credentials cannot revoke previously copied ciphertext and keys.
