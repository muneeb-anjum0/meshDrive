# ADR 0020. Private IPv4 storage nodes

Accepted for Phase 9.3. Extends [authenticated storage](0016-authenticated-storage.md).

Run a native Fedora coordinator with local HTTPS clients. Keep the console and bearer API on loopback. The coordinator initiates TLS 1.3 to an explicit set of private IPv4 socket addresses. Use reserved DHCP leases, matching IP SANs, a dedicated CA and one credential per node. Allow only the coordinator's LAN source through each host firewall. Nodes need no peer connectivity. No inbound router rules, discovery or remote administrator listener are required.

The trusted operator owns the CA, cluster master key, metadata, private configuration and assignment of failure-domain labels. Nodes run as unprivileged service users with private storage. They receive encrypted payloads, their own TLS identity and a verifier. An outage can block reads or writes. Restarting the sole coordinator restores access only if its metadata and key survive. A LAN is not a guarantee of availability or isolation.

Exact addresses avoid dynamic DNS resolution and broad subnet grants. Changing addresses requires a planned migration. Docker service names remain a separate lab option. A container coordinator with native nodes adds host routing, mount and firewall responsibilities. Containers across computers require private routing and stable addresses too. Neither is the reference installation. Isolated containers exercise the IP path in CI. Existing loopback and Compose modes remain available.

Retain the existing preference for distinct declared domains with fallback to distinct logical nodes. Labels cannot attest physical independence. Capacity is an observation, never a reservation. Native Windows deployment is unsupported pending filesystem, permission and durability work. Pairing, mobile hosts, public reachability, consensus and coordinator failover are outside this decision.
