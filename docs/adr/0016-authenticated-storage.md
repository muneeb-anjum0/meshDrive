# ADR 0016. Authenticated generations and protected transport

Accepted for Phase 6. Implements ADR 0006 and updates the transport and replication decisions in ADRs 0007, 0014 and 0015.

A node has to validate an immutable PUT, retry it and report its physical size without access to file contents. A plain digest detects damage but a writer can replace it. We therefore keep BLAKE3 for physical checks and add coordinator-only XChaCha20-Poly1305 authentication. RustCrypto supplies the combined construction. The long random nonce avoids coordinating a persistent counter with SQLite commits and crash recovery. Random collisions remain theoretically possible.

One independently generated 256-bit data key per cluster keeps provisioning simple. It has exactly one cryptographic purpose. No password stretching or additional data-key hierarchy is needed. The persisted fingerprint identifies a high-entropy key. It cannot recover a lost key. Compromise affects all generations under that key. Rotation would require a separate migration and recovery plan.

The claim owner seals a new generation once. Binding stable identities and content in AAD permits copying to another node without key access. Binding a filename, replica, endpoint or RF would break sharing. Equality leakage is accepted for cluster-wide deduplication. Extension depends on a valid source even when a client resubmits the original bytes.

Use TLS 1.3 with private CA server authentication and independent bearer tokens. This retains the existing enrollment and revocation model without a second client PKI. Stolen tokens remain replayable until replaced. Node UUID checks supplement host verification. The administrator controls trusted endpoints. We do not provide mutual TLS or certificate revocation checking.

Existing development stores retain their old namespace, network protocol and format only by explicit opt-in. The immutable cluster policy prevents reinterpretation. We chose separate clusters over changing the bytes behind existing reservations and receipts.

See [wire format and operations](../security/secure-cluster.md) and [verification](../phases/phase-06-report.md).
