# Recovery, draining and retained payloads

## Phase 8 implementation

Use [repair and node commands](../cli/commands.md) to inspect jobs, attempts, capacity blockers and retirement gates. The coordinator owns all work and rechecks safety.

This is the implemented Phase 7 contract for encrypted remote clusters. The original reclamation design remains deferred. [ADR 0017](../adr/0017-automatic-recovery.md) explains the decision.

## Ownership

```mermaid
flowchart LR
    Operator -->|Admin HTTPS| Coordinator
    subgraph Coordinator
      Driver --> Poller
      Driver --> Scan
      Driver --> Scrub
      Scan --> Jobs[(SQLite jobs)]
      Scrub --> Jobs
      Jobs --> Repair
      Repair --> Shared[Generation lock and ledger]
      Upload --> Shared
    end
    Shared -->|TLS and node token| Node
    Node --> Disk[Immutable MDCH]
```

Maintenance starts with the secure serving driver. The driver owns nested repair and scrub futures. They register with the same lifecycle controller as foreground requests. Admission closes on shutdown. Dropping these futures cannot cancel a PUT that already reached a node. The next startup reconciles its durable owner. Blocking chunk authentication retains an operation guard and transport permit until it returns. The singleton protects authoritative operations and pool shutdown.

## Protection and detection

```mermaid
flowchart TD
    Page[Next 32 generation IDs] --> RF[Maximum RF of committed references]
    RF --> Wanted{Positive RF and too few verified active owners?}
    Wanted -->|No| Cancel[Cancel obsolete waiting job]
    Wanted -->|Yes| Short{Active receipts below RF?}
    Short -->|Yes| Queue[Queue once]
    Short -->|No| Damage{Bad observation or prolonged shortage?}
    Damage -->|Yes| Queue
    Damage -->|No| Observe[Wait for evidence]
```

A durable receipt matches the authoritative generation descriptor and ledger. Historical receipts survive a failed read. Structural protection counts active durable owners, availability counts active owners with fresh healthy polls, and verified protection also requires a recent VALID observation. The health interval is `health_stale_after_secs`. Protection uses an integrity window of the greater of 300 seconds and that interval, with one second of future clock tolerance. The older replication aggregate uses the health interval for both. The two summaries can therefore differ.

The highest RF across committed files wins. Deletion removes that file from this calculation. Detection walks a persisted UUID cursor, at most 32 generations per pass. A full cycle can take several intervals. A blocked generation with no current verified copy is not evidence of permanent loss. An authenticated 404 on a confirmed placement records MISSING. An ambiguous publication remains UNCERTAIN. A timeout, rejected identity or failed credential cannot prove corruption.

```mermaid
flowchart LR
    Healthy -->|Poll fails| Unreachable
    Unreachable -->|Failure threshold| Offline
    Unreachable --> Grace[Outage clock]
    Offline --> Grace
    Grace -->|Persistent shortage| Evaluate
    Unreachable -->|Healthy poll| Recheck
    Offline -->|Healthy poll| Recheck
    Recheck -->|Authenticated GET| Healthy
```

The first failed observation starts the outage clock. A healthy return ends it. A stale poll can qualify after its freshness window plus grace. A bad integrity observation or a structural shortage can trigger earlier work. A successful transport probe alone does not clear corruption.

## Claims and scheduling

```mermaid
stateDiagram-v2
    [*] --> PENDING
    PENDING --> RUNNING: atomic claim
    RUNNING --> RETRY_WAIT: interrupted or uncertain
    RUNNING --> BLOCKED: capacity or no usable source
    RETRY_WAIT --> RUNNING: due
    BLOCKED --> RUNNING: due
    RUNNING --> COMPLETED: verified target met
    RUNNING --> CANCELLED: obsolete
    PENDING --> CANCELLED: obsolete
    BLOCKED --> CANCELLED: obsolete
    RETRY_WAIT --> CANCELLED: obsolete
```

A partial unique index excludes duplicate open jobs. The scheduler selects from the oldest 64 due jobs, preferring a single verified copy, then structural shortage, integrity failure, prolonged outage and drain. Due time and job ID break ties. The local singleton joins each batch before the next. An unfinished RUNNING claim left by a failed final transaction is recovered before dispatching a new batch. Each attempt owns one UUID. Conditional transitions check the job and owner. Terminal rows remain as history. Later incidents can create new jobs.

A transactional final check reads the current live RF and verified active placements. A lost reference cancels work. A newly satisfied target can finish without another PUT. Waiting jobs superseded by other work are cancelled. Temporary failures retry after `min(retry_max, retry * 2^(attempts - 1))` seconds. The exponent saturates. A blocked claim remains retryable. No network call runs inside a database transaction. Permanent configuration issues need operator intervention.

## Reconstruction

```mermaid
sequenceDiagram
    participant Worker
    participant SQLite
    participant Source
    participant Destination
    Worker->>SQLite: Claim and recheck demand
    Worker->>Source: GET recorded generation
    Source-->>Worker: Canonical ciphertext
    Worker->>Worker: Verify identity, physical digest and AEAD
    Worker->>SQLite: Reserve one eligible destination
    Worker->>Destination: PUT unchanged envelope
    Destination-->>Worker: Receipt or verified publication
    Worker->>Destination: GET and authenticate replacement
    Worker->>SQLite: Confirm attempt then recheck live RF
```

```mermaid
flowchart TD
    Owner[Recorded owner] --> Verify{Pinned UUID, exact size and BLAKE3?}
    Verify -->|No| Next[Try another owner]
    Verify -->|Yes| AEAD{MDCH, AAD, tag and plaintext digest?}
    AEAD -->|No| Next
    AEAD -->|Yes| Keep[Retain original ciphertext buffer]
    Next -->|Exhausted| Block[Block without publication]
    Next -->|More| Owner
```

The coordinator verifies complete chunks. A node's physical digest cannot replace AEAD. No replacement gets a new nonce, generation, key or payload digest. DRAINING nodes may supply bytes but cannot satisfy the post-drain RF. RETIRED nodes are excluded, including emergency reads. Re-enrollment cannot silently replace a retained identity.

```mermaid
stateDiagram-v2
    [*] --> RESERVED: debit envelope length
    RESERVED --> RELEASED: abort before dispatch
    RESERVED --> WRITING: dispatch fence
    WRITING --> CONFIRMED: verified receipt and readback
    WRITING --> UNCERTAIN: timeout or interruption
    CONFIRMED --> SETTLED: causally fresh idle poll
    UNCERTAIN --> SETTLED: durable verify plus authenticated GET
    UNCERTAIN --> UNCERTAIN: absent or inconclusive
```

Destinations use the existing eligibility, failure-domain preference, capacity ordering and 32-owner cap. One attempt can add copies sequentially. Insufficient capacity can leave useful partial progress. A node verification that syncs the object and its directory, followed by an authenticated GET, can reconcile a matching uncertain ledger attempt for an active generation. The transaction matches the attempt and descriptor, fences older polls and grants no free space. Only a later capacity observation can restore credit. Legacy attempts without a ledger, retired generations and negative probes can leave charges unresolved. Never overwrite a bad copy to free a slot.

```mermaid
flowchart LR
    Return[Node returns] --> Identity[Verify service identity and health]
    Identity --> Fetch[Inspect recorded bytes]
    Fetch -->|Valid| Count[Recompute live RF and excess]
    Fetch -->|Invalid| Suspect[Exclude invalid copy]
    Count --> Retain[Retain additional copies]
```

## Scrubbing and limits

```mermaid
flowchart LR
    Due[Eight least recently scheduled generations] --> Persist[Persist schedule]
    Persist --> Owners[Inspect bounded owners]
    Owners --> Physical[Physical verification]
    Physical --> Crypto[Coordinator authentication]
    Crypto --> Observe[Update observations]
    Observe --> Evaluate[Recheck risk and checkpoint]
```

Configure the coordinator before its TLS table or use a TOML section.

```toml
[recovery]
interval = 5
outage_grace = 300
workers = 1
scrub_interval = 60
scrub_workers = 1
retry = 10
retry_max = 3600
```

Times are seconds. Grace accepts 0 through 604800. Other delays accept 1 through 86400 with retry no greater than retry_max. Each worker count accepts 1 through 4. Each worker issues at most one node operation at a time. At most eight maintenance operations can target one node and the shared transport has 16 permits. Each generation attempt has a 120-second deadline in addition to individual request limits. Maintenance sleeps between batches. Scrubbing schedules up to eight generations and checkpoints successful inspections separately. An interrupted inspection rotates back into consideration. An inspection can finish with negative observations. It never certifies the entire store.

Large clusters may need shorter scrub intervals, more workers or manual verification. If a full sweep exceeds the evidence window, conservative drain checks may remain blocked. CPU, network and disk still compete with foreground work. No bandwidth reservation is promised.

## Drain and retirement

```mermaid
flowchart TD
    Active -->|Admin drain| Draining
    Draining -->|Admin cancel| Active
    Draining --> Exclude[Exclude from new placements]
    Exclude --> Replace[Rebuild required copies elsewhere]
    Replace --> Check{Fresh verified peers since drain and no unresolved writes?}
    Check -->|No| Draining
    Check -->|Yes| Ready[Safe at last observation]
    Ready -->|Admin retirement and transactional recheck| Retired
```

Retirement must follow draining. The transaction rechecks every relevant live dependency against distinct current active owners, their fresh health and post-drain verification. Pending or uncertain writes to the node block retirement. A blocked drain can be cancelled. It is safe to keep an extra copy created before cancellation. A new upload cannot commit if only draining or retired owners meet RF. No source objects, credentials or registry history are removed.

## Restart and cleanup

```mermaid
flowchart TD
    Lock[Acquire singleton and load key] --> Key[Migrate and validate policy]
    Key --> Fence[Invalidate interrupted claims]
    Fence --> Abort[Abort incomplete ledger owners]
    Abort --> Release[Release undispatched reservations]
    Abort --> Hold[Keep uncertain writes charged]
    Abort --> Preserve[Retain confirmed replacements and drains]
    Preserve --> Resume[Resume scheduled scans and retries]
```

```mermaid
flowchart TD
    Known[Known placement] --> Class{Ledger and reference checks}
    Class --> Pending[Upload or repair]
    Class --> Uncertain[Uncertain or undispatched]
    Class --> Live[Referenced or excess candidate]
    Class --> None[Unreferenced]
    Unknown[Absent from restored metadata] --> Outside[Outside coordinator inventory]
    Pending --> Keep[No physical delete]
    Uncertain --> Keep
    Live --> Keep
    None --> Keep
    Outside --> Keep
```

The orphan endpoint classifies metadata rows, including unpublished intentions. It cannot enumerate unknown node objects or determine whether a restored snapshot predates an upload. Active reads can outlive logical deletion. No classification authorizes physical removal. Recovery needs the original SQLite metadata, correct key and at least one intact accessible source. An outage of the coordinator halts all automated work. See [secure backup](../security/secure-cluster.md) and [the client API](../api/client-api.md).
