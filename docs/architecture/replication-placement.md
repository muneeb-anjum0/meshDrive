# Replication, placement and capacity accounting

## Requirements and destinations

A remote upload requests 1 through 5 copies, default 2. Local storage supports 1. Each committed file keeps its own requirement. For generation G, the protection target is the maximum RF among committed files referencing G. A logical delete removes that reference from the calculation without touching disk. Empty files have no generation requirement.

```mermaid
flowchart TD
    Input[Encoded length and copies still needed] --> Eligible[Active, healthy, fresh, compatible and sufficient space]
    Eligible --> Exclude[Exclude owners and unresolved attempts for this generation]
    Exclude --> Enough{Enough distinct nodes?}
    Enough -->|No| Reject[HTTP 507]
    Enough -->|Yes| Rank[Prefer a new known domain then more free bytes then lowest UUID]
    Rank --> Choose[Select once and record the domain]
    Choose --> More{More needed?}
    More -->|Yes| Rank
    More -->|No| Debit[Persist all intentions and debits in the same transaction]
```

The coordinator validates domain labels as 1 to 64 ASCII letters, digits, dots, underscores or hyphens. Missing labels provide no independence evidence. Equal or unknown labels are allowed. `reduced_domain_diversity` counts generations with fewer distinct known domains than the target. This soft preference gives no guarantee of separate disks or balanced load. DRAINING nodes remain readable. [Drain and retirement](recovery-repair.md) require admin authorization.

## Reuse and partial failure

```mermaid
flowchart TD
    Digest --> Active{Active generation?}
    Active -->|No| Claim[Claim new identity]
    Active -->|Yes| Match[Authenticate canonical bytes and compare input]
    Match --> Verify[GET and independently check existing owners]
    Verify --> Sufficient{Enough good copies?}
    Sufficient -->|Yes| Stage[Stage manifest entry]
    Sufficient -->|No| Source{At least one verified?}
    Source -->|No| Stop[Fail without a new manifest]
    Source -->|Yes| Missing[Reserve missing copies]
    Claim --> Missing
    Missing --> Put[Publish identical bytes]
    Put --> Confirm{All required receipts?}
    Confirm -->|Yes| Stage
    Confirm -->|No| Keep[Keep good copies and unresolved charges]
    Keep --> Retry{Eligible replacements and rounds left?}
    Retry -->|Yes| Missing
    Retry -->|No| Stop
```

New creation uses a fenced upload claim. A singleton coordinator uses 64 mutexes indexed by generation to serialize concurrent extension. Unrelated generations can share a mutex. SQLite transactions end before network calls. Each chunk shares one immutable buffer across up to five writes. The data path has 16 permits, three placement rounds, and up to three PUT attempts per destination. Polling and enrollment have separate bounds. A failed extension preserves earlier manifests. No remote error switches the transport to local storage.

## Reservation ledger

```mermaid
stateDiagram-v2
    [*] --> RESERVED: atomic debit
    RESERVED --> WRITING: fenced dispatch
    RESERVED --> RELEASED: cancellation before dispatch
    WRITING --> CONFIRMED: matching durable evidence
    WRITING --> UNCERTAIN: unresolved or interrupted
    CONFIRMED --> SETTLED: accepted idle poll
```

The ledger key is a unique attempt bound to upload, generation, node and encoded length. A placement starts in WRITING even while its ledger row is RESERVED. Only the owning attempt can dispatch or confirm. PUT must return the pinned owner and matching creation status, generation, length and BLAKE3 digest. A lost response can be reconciled by a matching authenticated verification. A HEAD or negative probe cannot resolve a delayed PUT. Only CONFIRMED and SETTLED ledger states support new durable receipts. Historical receipts predate the ledger.

Let A be stored allocatable bytes. The node reports B after quota, managed bytes, staging, node reservations, filesystem availability and safety reserve. The node checks physical admission again. For payload P, SQLite requires A ≥ P and replaces A with A − P once per destination. Confirmation adds nothing back. A poll snapshots a per-node epoch before HTTP. A changed epoch discards its result. Timestamps bound observation age and future skew, while epochs determine causal ordering.

* With no pending work or uncertainty an accepted idle poll replaces A with B and settles confirmed debits. Charging those bytes again would count managed data twice.
* With pending bytes W or uncertain bytes U, use the smaller of A and max(0, B − W − U). W includes RESERVED and WRITING. Busy node telemetry also prevents credit and settlement. This conservative ceiling can temporarily withhold overlapping space. An ambiguous write can keep space unavailable indefinitely. A legacy uncertain write without a ledger freezes allocation on that node.
* A terminal upload releases untouched reservations once. When telemetry is frozen, credit waits for a new accepted idle observation. Dispatched attempts stay charged. SQLite state predicates make repeated cleanup safe.

For example, reserving 40 of 100 leaves 60. A competing 70-byte request fails. A poll started before that debit cannot restore 100. After confirmation a fresh report of 60 leaves 60. If the write times out, a later report of 100 still allows at most 60.

```mermaid
flowchart LR
    Lock[Acquire singleton] --> Migrate[Validate and migrate]
    Migrate --> Abort[Abort interrupted uploads]
    Abort --> Release[Release undispatched attempts]
    Abort --> Hold[Keep ambiguous writes charged]
    Abort --> Retain[Keep confirmed placements and committed files]
    Release --> Retire[Retire unfinished creations]
    Hold --> Retire
    Retain --> Retire
    Retire --> Ready[Admit work and resume polling]
```

## What a read proves

```mermaid
flowchart TD
    Receipt[Durable placements] --> Structure[Compare historical count to target]
    Receipt --> Check[Last payload observation]
    Check --> Bad[Missing or corrupt]
    Check --> Unknown[Unknown, stale or inconclusive]
    Check --> Valid[Recently verified]
    Valid --> Health{Fresh healthy owner?}
    Health -->|Yes| Available[Observed readable]
    Health -->|No| Uncertain[Availability unproven]
```

The cluster summary counts each referenced generation once. `under_replicated` measures structural receipt shortage. `insufficient_recent_verification` counts generations below target using recent positive payload observations on fresh healthy non-retired owners. `no_observed_readable_copy` means zero such observations. These are snapshots. A healthy poll cannot refresh a payload digest. Outages preserve historical confirmation. Observation categories can overlap, for example a missing object on a now offline node.

Within a tier prefer fresh healthy owners, then positive observations, then ascending UUID. Suspect missing or corrupt copies come last and must pass a new full GET. At most 32 confirmed owners can accumulate per generation, including extensions. Each is tried at most once per entry. Invalid digest headers, wrong identities, timeouts and short bodies cannot supply plaintext. Verify the envelope, plaintext and final file before releasing the final frame. Explicit verification inspects all owners and reports counts by manifest entry. The secure scheduler re-evaluates these observations separately.

See [ADR 0015](../adr/0015-replication.md) and the [metadata model](metadata-model.md).
