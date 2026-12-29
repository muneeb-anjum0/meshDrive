# ADR 0021. Operator-mediated device onboarding

Phase 9.4 extends [ADR 0020](0020-private-lan.md). Keep the management API on loopback.

| Approach | Operational cost and trust |
| --- | --- |
| Printed manual commands | Compatible with existing clusters. The administrator must repeat TOML, signing and file permission work. |
| Local setup helper and authenticated console | Two file transfers through an existing trusted channel and explicit operator checks. Reuses existing TLS and enrollment handlers. |
| Separate public-facing pairing broker or enrollment authority | Adds network exposure, trust bootstrap, revocation, lifecycle state and maintenance. Defer consideration of established enrollment services until there is a managed identity requirement. |

Select local configuration generation with OpenSSL PKCS#10 requests and X.509 certificates. There is no listener, pairing password or new authentication protocol. Use an authenticated, confidential channel for file transfer. Operators compare SHA-256 file fingerprints independently. Verify the device and address before authorizing its request. A fingerprint identifies the file, not the person.

A node owns its private key, UUID, storage marker and quota. The coordinator operator explicitly allowlists private endpoints, reviews the request, uses the operator CA to issue a service certificate and retains the per-node bearer. The return file contains a verifier and public certificates only. Keep it private. The browser receives only proposed public registration fields and a credential path. An authenticated administrator must approve the actual enrollment. Existing coordinator admission, identity, protocol, credential, health and capacity checks remain authoritative. The helper cannot enroll a node merely by signing a CSR.

Unsigned requests are eligible for signing for 24 hours. A local rejection record prevents later issue of that request on this installation. A refreshed request retains the original key and UUID. Previously issued certificates have their own validity. Cancelling a review never revokes a certificate or changes coordinator state. Dismissed console drafts are discarded. Recheck durable registrations before resubmitting after a lost response. Local setup and issuance use private persistent directories, file locking and atomic publication. Retain partial state and resume with the same inputs. Manual Phase 9.3 configurations remain independent and supported.

The source installation targets unprivileged Fedora users. Existing container labs remain separate. The operator manages the firewall, service activation, CA custody, file transfer, updates and backup. Mobile, discovery, automatic renewal, cross-host installation, Windows and release distribution are excluded.
