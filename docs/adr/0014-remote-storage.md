# ADR 0014 · Single-copy remote storage

Phase 4 record. [ADR 0015](0015-replication.md) supersedes single-copy placement and capacity accounting. The transport and trust boundary remain in effect.

## Decision

A cluster chooses local development or remote storage at creation. Migration 0002 adds a local default for older databases. Changing the configured mode on an existing database fails startup. Export files through the local API and upload them to a fresh remote cluster for an explicit transition. Keep the original until every file verifies.

The coordinator owns SQLite, filenames, generation claims, manifests, plaintext hashes and the MDDEV01 development encoding. Both modes use the same upload and reconstruction code. The remote PayloadTransport resolves placement metadata for each operation, checks its digest and length against the caller, and sends opaque bytes over authenticated HTTP. Only local mode opens the coordinator payload directory.

## Identity and trust

Use a separate protected state and storage directory per node. The node locks both. First start generates a UUIDv4 or takes the provisioned expected ID. The state node.id and storage .meshdrive-node-id must agree. File contents and parent directories are synchronized. A partial initialization or lost identity over a storage layout requires operator recovery from a matching backup. Never assign an old identity to an empty replacement disk.

Provision a random 32-byte value per node encoded as hex. Place the ASCII token in the coordinator's state_dir/credentials/<node UUID> and its lowercase SHA-256 hex verifier on the node. Use mode 0600. Hash the token without a newline. Load the verifier at startup. Rotate offline by replacing both files and restarting. The admin token is separate. Protect the host, config, SQLite directory, DNS and enrollment authority. A trusted administrator controls the endpoint that receives a token. HTTP exposes tokens and data to network observers. Restrict this deployment to loopback or a trusted isolated container network.

## Consistency

When the plaintext digest already exists the coordinator verifies the confirmed generation before reuse. Otherwise it selects the fresh healthy ACTIVE compatible node with most allocatable space, breaking ties by ascending node UUID. SQLite records WRITING and reduces the capacity estimate before PUT. The next poll refreshes the estimate. Each node separately reserves quota and filesystem headroom, including concurrent reservations. Startup counts payloads and staging files. A duplicate can verify even when quota is full.

The node checks length and BLAKE3, publishes through the immutable local store and acknowledges after synchronization. A timeout can mean publication succeeded. The coordinator verifies the same UUID, length and digest and retries only that immutable request, up to three PUTs. Failed or interrupted writes can leave UNCERTAIN placements. Restart sweeps unfinished WRITING rows. A conditional confirmation checks claim ownership before activation. File commit follows generation activation. Unreferenced or ambiguous objects remain on disk.

Read only CONFIRMED placements. Check the physical digest header, byte count, actual BLAKE3, decoded chunk and final file digest. A late failure truncates an already started HTTP response. Clients must reject incomplete transfers and discard partial output.

## Operations

Up to eight concurrent poll operations check identity, protocol, health and capacity. Failure removes eligibility immediately. Repeated failures reach OFFLINE at the configured threshold. A successful poll restores HEALTHY. Stale observations cannot authorize placement. No background repair, encryption, physical deletion or alternate replica exists. A single host running four processes exercises network and process isolation while sharing its hardware failure domain.

## Audit amendments

Migration 0003 enforces one placement per generation. Before attaching any remote generation to a file, SQLite checks the active generation, receipt state, verification timestamp, plaintext length and physical digest and length within the commit transaction. The coordinator checks the whole-file digest before yielding the last frame and checks an empty file before returning its response.

The coordinator serializes enrollment and checks for duplicate endpoints and IDs before loading the token. Administrative access and the first endpoint mapping remain trusted. The node checks the intended owner ID on payload requests and echoes its identity. The coordinator requires the expected identity on receipts, reads and verification. A lost response body can be reconciled through independent verification. A contradictory receipt fails closed.

The poller starts immediately and skips missed ticks. Clocks must be synchronized. A poll rejects stale observations and timestamps more than one second ahead. Selection and the subsequent capacity debit both check freshness. Observed capacity remains an estimate. The node samples free space while holding the same lock that protects reservation settlement. A panic with an outstanding reservation conservatively accounts for the bytes until restart.

Upload cleanup is armed before the first SQLite commit can finish. Shutdown closes admission and joins polling, waits for authoritative work, closes SQLite and finally releases coordinator ownership.
