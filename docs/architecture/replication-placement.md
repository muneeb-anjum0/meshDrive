# Replication, Placement & Capacity Accounting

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
    IN_FLIGHT --> CONFIRMED : Node 200/201 OK
    IN_FLIGHT --> UNCERTAIN : Network timeout / Coordinator crash
    RESERVED --> RELEASED : Upload aborted before PUT
    UNCERTAIN --> CONFIRMED : Reconciled via HEAD/exists
    UNCERTAIN --> RELEASED : Confirmed absent on node
```

- **Allocatable Bytes Formula (Coordinator):**
  `allocatable_bytes = min(configured_quota_bytes, physical_free_bytes + managed_used_bytes) - managed_used_bytes - sum(active_reservations WHERE state IN ('RESERVED', 'IN_FLIGHT', 'UNCERTAIN'))`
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
