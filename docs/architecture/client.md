# Client architecture

[ADR 0018](../adr/0018-client.md) records the boundary. The [command reference](../cli/commands.md) describes recovery actions and exit codes.

## Clients and authority

```mermaid
flowchart LR
    Terminal[meshdrive CLI] --> SDK[meshdrive-client]
    Rust[Rust caller] --> SDK
    SDK --> DTO[meshdrive-protocol]
    SDK -->|HTTPS| C[Coordinator]
    C --> DB[(Metadata)]
    C --> Nodes[Storage nodes]
```

## Profile and credential

```mermaid
flowchart TD
    Flags[Options and environment] --> Select[Select profile]
    File[Private TOML] --> Select
    Select --> Origin[Origin and CA]
    Input[Hidden input or protected automation] --> Login[Validate cluster access]
    Origin --> Login
    Login -->|Success| Secret[Private credential file]
    Secret --> Check{Matching trust settings}
    Origin --> Check
    Check -->|Yes| Session[Authenticated requests]
    Check -->|No| Stop[Require login]
```

## Requests

```mermaid
sequenceDiagram
    participant S as SDK
    participant C as Coordinator
    S->>C: TLS 1.3 with explicit CA and SAN validation
    S->>C: GET health without bearer
    C-->>S: Protocol version
    S->>C: GET ready without bearer
    C-->>S: Secure mode and default RF
    S->>C: Typed v1 operation with bearer
    C-->>S: HTTP status and body
    S->>S: Check framing, bounds and typed response
```

## Upload

```mermaid
flowchart LR
    Open[Open regular source] --> Hash[Hash and rewind]
    Hash --> Send[Stream with size and digest]
    Send --> Wait[Await commit]
    Wait -->|Matching 201| Done[Return file ID]
    Wait -->|Known rejection| Failure[Report failure]
    Wait -->|Lost acknowledgment| Unknown[Reconcile transfer history]
```

## Download

```mermaid
flowchart TD
    Inspect[Inspect committed metadata] --> Temp[Pin directory and create sibling]
    Temp --> Stream[Count and hash while writing]
    Stream --> Check{Length and digest match}
    Check -->|No| Drop[Discard staging file]
    Check -->|Yes| Sync[Flush and sync]
    Sync --> Mode{Overwrite authorized}
    Mode -->|No| Exclusive[Atomic no replace]
    Mode -->|Yes| Replace[Atomic rename]
    Exclusive -->|Existing| Drop
    Exclusive -->|Success| Directory[Sync parent]
    Replace --> Directory
```

## Outcomes

```mermaid
flowchart LR
    Run[Operation] --> Success[Success 0]
    Run --> Local[Usage 2 or local IO 6]
    Run --> Access[Auth 3 or transport 4]
    Run --> Remote[General failure 1]
    Run --> Report[Integrity 5 or degraded 8]
    Run --> Uncertain[Unknown outcome 7]
    Run --> Cancel[Interrupted 130]
```

## Node administration

```mermaid
stateDiagram-v2
    [*] --> Active: Enroll through coordinator
    Active --> Draining: Request drain
    Draining --> Draining: Inspect remaining dependencies
    Draining --> Active: Cancel
    Draining --> Retired: Explicit retirement and server recheck
```

## Repair monitoring

```mermaid
flowchart TD
    Manifest[Inspect file manifest] --> Generation[Generation ID]
    Generation --> Protection[Read protection]
    Generation --> Evaluate[Request evaluation]
    Evaluate --> Worker[Coordinator recovery]
    Worker --> Jobs[List repair jobs]
    Jobs --> Job[Inspect latest attempt]
    Job -->|Blocked| Resource[Check sources and available capacity]
    Job -->|Completed| Protection
```
