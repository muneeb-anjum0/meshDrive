# Replication, Placement & Capacity Accounting

## Phase 4 implementation

Only one copy is supported. Rank fresh healthy active candidates by descending allocatable bytes and ascending UUID. Node quota remains authoritative.

```mermaid
stateDiagram-v2
    [*] --> Healthy: verified enrollment
    Healthy --> Unreachable: failure below threshold
    Healthy --> Offline: first failure at threshold one
    Unreachable --> Offline: threshold
    Unreachable --> Healthy: success
    Offline --> Healthy: success
```

See [ADR 0014](../adr/0014-remote-storage.md) for the current contract. The original design below includes future capabilities.

## Future design reference

> **Status:** Phase 0 Architecture Specification (Pre-Implementation).

## 1. Replication Semantics

- **Default Replication Factor (`RF`):** `2` (configurable `1..=5`; `RF=1` explicitly permitted for single-node development with a clear warning that no node-loss redundancy exists).
- **Distinct Node Invariant:** All `RF` replicas of a `ChunkGeneration` MUST reside on distinct `NodeId`s.
- **Deduplication + RF Rule:** When an upload deduplicates against an `ACTIVE` chunk whose current `CONFIRMED` healthy replica count is `< upload.replication_factor`, the upload **must** copy the existing encrypted envelope to additional eligible nodes until `confirmed_replicas >= RF` before committing.
- **Commit Evidence:** A replica counts toward upload commit only after the storage node returns `200/201` confirming `sync_all()` + atomic rename + `PayloadDigest` match.

---

## 2. Deterministic Capacity-Aware Placement

For a chunk of `payload_length` bytes requiring `K` new replicas:
1. **Filter Eligible Nodes:**
   - `operational_intent == ACTIVE` (excludes `DRAINING`, `RETIRED`)
   - `observed_health == HEALTHY` (excludes `REGISTERED`, `UNREACHABLE`, `OFFLINE`)
   - `node_id` not already holding a replica of this `generation_id`
   - `allocatable_bytes >= payload_length`
2. **Failure-Domain Awareness (Soft Preference):** Prefer nodes in distinct `failure_domain` labels when available; if insufficient distinct domains exist, still satisfy `RF` across distinct `NodeId`s rather than failing unnecessarily, while surfacing a placement warning.
3. **Deterministic Selection:** Sort eligible nodes by `allocatable_bytes DESC, node_id ASC` and pick the top `K`. If `< K` eligible nodes exist, reject with `INSUFFICIENT_REPLICAS` or `INSUFFICIENT_CAPACITY`.

---

## 3. Capacity Reservation Lifecycle

```mermaid
stateDiagram-v2
    [*] --> RESERVED : DB row inserted before HTTP PUT
    RESERVED --> IN_FLIGHT : HTTP PUT started
    IN_FLIGHT --> CONFIRMED : Node 200/201 OK (held until next health obs)
    IN_FLIGHT --> UNCERTAIN : Network timeout / Coordinator crash
    RESERVED --> RELEASED : Upload aborted before PUT
    CONFIRMED --> RELEASED : NodeHealth observed_at > confirmed_at
    UNCERTAIN --> CONFIRMED : Reconciled via HEAD/exists
    UNCERTAIN --> RELEASED : Conservative expiry / node tombstone confirmed
```

- **Preventing Double-Allocation & Double-Counting:** When a `PUT` is acknowledged (`CONFIRMED`), the reservation is **not** immediately `RELEASED`—it remains counted against `allocatable_bytes` until a fresher `node_health` observation (`observed_at > confirmed_at`) reflects the new `managed_used_bytes`. This prevents allocating the same physical space twice in the window between write ack and health poll, while avoiding permanent double-counting.
- **Ambiguous `HEAD` Responses:** A remote `HEAD` returning `404` does not prove a delayed `PUT` cannot still arrive. `UNCERTAIN` reservations remain held until a bounded operation expiry window elapses (or the node records a tombstone for that `generation_id`).
- **Checked Arithmetic:** All capacity calculations use `checked_add`/`checked_sub` (or explicitly justified `saturating_sub` for display-only available capacity) so unsigned underflow never produces fictitious capacity.
- **Allocatable Bytes Formula (Coordinator):**
  `allocatable_bytes = configured_quota_bytes.min(physical_free_bytes.saturating_add(managed_used_bytes)).saturating_sub(managed_used_bytes).saturating_sub(active_reservations_bytes)`
  where `active_reservations_bytes` sums `RESERVED`, `IN_FLIGHT`, `UNCERTAIN`, and un-absorbed `CONFIRMED` reservations.
- **Node-Side Independent Enforcement:** Storage nodes enforce `managed_used_bytes + incoming_bytes <= configured_quota_bytes` and check `statvfs` free space on every `PUT`, returning `507 Insufficient Storage` if exceeded.

---

## 4. Capacity Accounting Definitions

| Metric | Definition |
|---|---|
| **Configured Capacity** | Sum of `configured_quota_bytes` across non-retired nodes |
| **Physical Free Space** | Sum of OS-reported `physical_free_bytes` on healthy nodes |
| **Managed Used Space** | Sum of `payload_length` of stored `.mchk` files on nodes |
| **Reserved Capacity** | Sum of `RESERVED + IN_FLIGHT + UNCERTAIN` reservation bytes |
| **Logical Stored Bytes** | Sum of `files.size_bytes` for `COMMITTED` files |
| **Deduplication Savings** | `sum(file_chunks.plaintext_length) - sum(distinct ACTIVE chunks.plaintext_length)` |
| **Replication Overhead** | `Managed Used Space - sum(distinct ACTIVE chunks.payload_length)` |
| **Estimated Allocatable Logical** | Explicitly labeled estimate (`min_node_constrained_allocatable / default_rf`), never presented as exact |
