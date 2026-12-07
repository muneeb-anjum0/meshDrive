# ADR-0005: Replication (RF=2) Before Erasure Coding

- **Status:** Accepted
- **Context:** Redundancy is required to survive individual node failures, but erasure coding adds reconstruction complexity and higher minimum node counts.
- **Decision:** Use full-chunk replication with default `RF = 2` across distinct `NodeId`s (and explicit `RF = 1` option for single-node dev).
- **Alternatives:** Reed-Solomon erasure coding (e.g., 4+2).
- **Rationale:** `RF = 2` works cleanly on a 3-node cluster, keeps repair logic simple (copy verified encrypted envelope from 1 healthy source to 1 healthy destination), and avoids multi-shard partial-read complexity.
- **Consequences:** 2x raw storage overhead (100% replication overhead) compared to erasure coding.
- **Risks:** Losing 2 nodes simultaneously can cause data loss for chunks placed on that pair.
- **Reconsideration:** Post-MVP when cluster sizes exceed 4+ nodes and storage efficiency outweighs simplicity.
