# Private LAN storage

For new installations use [guided onboarding](onboarding.md). For manual setup use the [two-laptop instructions](two-laptops.md) for commands, certificate signing, installation and enrollment. [ADR 0020](../adr/0020-private-lan.md) explains the deployment choice. The reference uses native Fedora services, an ordinary user account per service where practical, reliable local filesystems and two computers that can reach each other. The console manages enrolled services. Installation runs locally and authorization requires operator review.

## Two computers and one coordinator

```mermaid
flowchart LR
  subgraph A[Computer A]
    Browser -->|HTTPS loopback 9443| C[Coordinator]
    CLI -->|HTTPS loopback 9443| C
    C --> DB[(SQLite and key custody)]
    C -->|TLS loopback 9444| First[Node A]
    First --> DiskA[(Volume A)]
  end
  subgraph B[Computer B]
    Second[Node B] --> DiskB[(Volume B)]
  end
  C -->|TLS private IPv4 port 9444| Second
```

A receives plaintext, chunks files, checks for shared content, encrypts new generations and commits their metadata after obtaining sufficient evidence. Nodes store opaque payloads. They never need the administrator token, CA signing key or cluster encryption key. Nodes do not need incoming public traffic, routes to each other or credentials for the console. Loss of the coordinator stops ordinary access even if every node is online. Protect its private directory and metadata together with the original master key. This phase provides no failover or tested backup product.

### Networking

Use a trusted private network and DHCP reservations. Check the addresses with `ip -4 address show` on each machine and the source address with `ip route get 192.168.1.22` on A. A guest SSID, client isolation, VPN routes, sleep or a local firewall can block connections. On B ask the network administrator to permit only A's reserved source IP to the node's TCP port on the intended interface. Do not open a whole zone, forward router ports or expose the console. For example, on Fedora with an existing restrictive firewalld zone, identify the active zone using `firewall-cmd --get-active-zones`. Substitute the actual zone and A's address in this administrator-only example. Check existing broader rules separately.

```bash
zone=home
rule='rule family="ipv4" source address="192.168.1.10/32" port port="9444" protocol="tcp" accept'
sudo firewall-cmd --zone="$zone" --add-rich-rule="$rule"
# Persist the same rule after checking reachability from A.
sudo firewall-cmd --permanent --zone="$zone" --add-rich-rule="$rule"
```

On removal use `--remove-rich-rule` with the same arguments for runtime and permanent settings. Local service operation needs no root privileges.

Coordinator `lan_node_endpoints` defaults to an empty list of exact socket addresses. Use RFC 1918 IPv4 addresses (10/8, 172.16/12 or 192.168/16) and explicit nonzero ports other than 443. The configured array contains address and port only. Enter the canonical HTTPS origin without a path at enrollment. LAN mode requires secure configuration and rejects combining the list with Docker service names. Native nodes require `private_lan=true` and the exact local private address, with Docker binding off. No LAN DNS names, address ranges, public IPs or IPv6 LAN endpoints. Existing local loopback and separate Docker name policies remain. Clients use dedicated CA trust, no redirects and no proxy. A node address change invalidates the stored endpoint and can invalidate the certificate. Restore its reservation. There is no automatic endpoint migration. Plan a supported drain and replacement while the old address still works.

### Identity and lifecycle

```mermaid
sequenceDiagram
  participant N as Node operator
  participant A as Coordinator operator
  participant C as Coordinator
  N->>A: UUID and CSR via verified channel
  A->>A: Verify UUID and CSR, authorize IP, sign certificate
  A->>N: Public CA, leaf certificate and verifier
  N->>N: Start node with private key and durable directories
  A->>C: Register UUID, endpoint, domain and reference
  C->>N: TLS, authenticated identity, health and capacity
  N-->>C: Protocol, identity and observed bytes
  C-->>A: Confirm enrollment or report conflict
```

Keep clocks synchronized. Verify remote readiness from A with `curl --noproxy '*' --cacert "$C/ca.pem" "https://$B_IP:9444/ready"`. The unauthenticated probe proves reachability and TLS verification. Enrollment also tests the node credential, persistent UUID and compatible protocol. On failure check the exact endpoint, duplicate IDs, credential path, service logs, certificate issuer, IP SAN, expiry and file ownership. Inspect the leaf with `openssl x509 -in "$N/server.pem" -noout -dates -ext subjectAltName`. The example uses a 365-day CA and 90-day leaves. Replace before expiry, verify trust, then restart affected services. There is no automatic issuance or rotation.

Keep all private files service-owned, 0600 or 0400, with private parent directories and no links. Never clone a running node's identity onto a different machine. Keep `state_dir/node.id`, `storage_root/.meshdrive-node-id`, the two directories, verifier, TLS identity and expected UUID together through restart or upgrade. Mismatched markers, missing paired identity or concurrent directory ownership can prevent startup. Resolve the mount and configuration before restarting. Avoid initialization on an empty mount point when a disk is missing.

```bash
systemctl --user status meshdrive-node.service
journalctl --user -u meshdrive-node.service -n 40 --no-pager
systemctl --user stop meshdrive-node.service
systemctl --user start meshdrive-node.service
systemctl --user restart meshdrive-node.service
```

For upgrades, confirm sufficient healthy replicas, stop one node, replace the executable with the tested compatible version and restart. Verify its original identity and capacity before proceeding. The user service retries failures every 15 seconds. Check `loginctl show-user "$USER" -p Linger` and validate startup after a real reboot. Stop the foreground coordinator with Ctrl+C and use the original config to restart. Sign in again after restart.

```mermaid
stateDiagram-v2
  [*] --> Active: enrollment confirmed
  Active --> Unreachable: failed poll
  Unreachable --> Offline: failure threshold
  Offline --> Active: same identity returns healthy
  Unreachable --> Active: successful poll
  Active --> Draining: operator requests evacuation
  Draining --> Active: cancel drain
  Draining --> Retired: dependencies clear and coordinator approves
```

This diagram follows an active node across an outage. Health and administrative intent are independent. A disconnected draining node remains draining. A sleeping, hibernating, powered-off or roaming laptop cannot serve data. Defaults are five-second polls, three failures to offline and a 30-second freshness window. Timeouts can delay detection. On return the next successful poll restores a health observation. Check protection separately. A new UUID needs new enrollment. Retirement is permanent and does not erase physical data. For planned removal use **Storage nodes → node → Start drain**, refresh remaining dependencies and blocked jobs, then retire only when approved. Add spare capacity first if necessary. Cancellation does not undo completed work.

## Capacity and placement

```mermaid
flowchart LR
  Q[Quota less managed, staging and reserved bytes] --> M[Smaller remaining budget]
  F[Filesystem free less safety floor and reservations] --> M
  M --> H[Coordinator health and freshness checks]
  H --> P[Active compatible nodes with placement space]
  P --> R[Transactional reservation]
  R --> W[Write and verify replicas]
  W --> D[Durable receipts and metadata commit]
```

The quota is a cap on managed storage. It does not preallocate a disk. Check `df -B1 "$STORE"`. Leave headroom for the operating system, other files and temporary writes. The default safety reserve is 64 MiB. The node checks free space using statvfs under its reservation lock. Change `quota_bytes` in the node configuration and restart the node. Existing bytes above a reduced quota remain readable. Placement space can drop to zero until capacity is restored. The coordinator refreshes the quota on a successful poll.

The summary counts configured non-retired quotas, then reachable fresh healthy quotas including draining nodes, then eligible active compatible quotas with positive placement space. Observed physical bytes include reachable managed payloads only. Last-known disconnected values are historical. The placement budget already reflects coordinator charges. Do not subtract reservations a second time. Logical size sums committed files and can count shared bytes repeatedly. Physical usage includes encryption overhead and copies, and may retain logically deleted content. Subtracting logical from physical does not isolate replication overhead. Overlapping volumes or multiple processes on one disk can overstate independently usable free space. Prefer one contribution per volume.

### Seven laptops

For a fresh Fedora pool install the coordinator once on A. Run [the guided node cycle](onboarding.md#request-storage-on-b) on A through G, selecting 300 GB each in this example. Use loopback for A, six reserved private addresses for B through G and seven distinct physical labels. Sign each request separately, reload added addresses, start each node and approve each registration. Confirm each new identity and check aggregate eligible space before the next addition. Different hardware and quotas work. Sleeping nodes lose eligibility and the coordinator must remain available for normal access. The alternative manual steps follow the diagram.

```mermaid
flowchart TB
  C[One coordinator] --> A[Host A · 300 GB]
  C --> B[Host B · 300 GB]
  C --> D[Host C · 300 GB]
  C --> E[Host D · 300 GB]
  C --> F[Host E · 300 GB]
  C --> G[Host F · 300 GB]
  C --> H[Host G · 300 GB]
  A --> X[Example generation · copy 1]
  F --> Y[Same generation · copy 2]
```

For manual installations repeat the manual provisioning steps for each host with a fresh UUID, key, certificate, verifier, credential and domain label. Append each private socket to the existing allowlist and restart the coordinator before enrollment. Retain all existing authorized addresses. Never repeat initial key creation. Each 300 GB quota is 300,000,000,000 bytes. Seven contribute 2.1 TB raw. Perfectly balanced empty nodes yield theoretical RF1, RF2 and RF3 limits of 2.1 TB, 1.05 TB and 700 GB respectively. The UI uses binary units (1 GiB = 1,073,741,824 bytes, 1 TiB = 1,099,511,627,776 bytes). Its estimate divides remaining placement space by default RF and shows zero when there are too few eligible nodes. Unequal disks, encryption, per-generation ownership, contention and sleeping nodes can reduce writable space. Deduplication can save space.

The coordinator chooses destinations by chunk. It prefers new known domains, then available space and node ID. It may use distinct nodes in the same domain. Assign a common label to every process on one machine. Distinct labels are operator assertions. Two successful intact copies on independent computers can tolerate one unavailable owner if the coordinator and a valid copy of every required chunk remain accessible. A missing or corrupt final copy cannot be reconstructed from nothing. Insufficient eligible destinations can reject an upload with HTTP 507. No RF downgrade is implied.

## Physical acceptance

Record the source revision, OS, addresses, volume paths, UUIDs, labels, quotas, timestamps and relevant screenshots privately. Omit tokens and keys.

1. On two real computers complete [guided onboarding](onboarding.md) or the [manual quick start](two-laptops.md). Set `C="$HOME/.local/share/meshdrive/coordinator"` for guided setup or use the manual path below. Check both identities and positive eligible space. On A create a unique test file with `head -c 1048576 /dev/urandom > "$C/probe.bin"`. Upload it at RF2. Record the file ID and generation UUID from Files → file → Manifest.
2. Inspect the coordinator's durable observations using the read-only command below. Replace the example variable with the actual generation UUID. Match the two distinct IDs to the machines and inspect the corresponding file locally on each computer.
3. Verify through the console. Download to a new destination and use `cmp "$C/probe.bin" "$HOME/Downloads/probe.bin"` with the actual saved path. Record verification status and byte comparison.
4. Restart B's service. Verify the unchanged UUID, storage marker, health, and another download. Separately reboot B and confirm the same facts including automatic service startup.
5. Disconnect B's network temporarily from its local console. Refresh until B is excluded from eligible capacity. Repeat download and comparison via A. Expect degraded observations. A new unique RF2 upload cannot place on just one eligible node.
6. Reconnect B on the same address. Confirm the original UUID returns without enrollment, refresh capacity, verify the file again and inspect generation protection. Record verified counts, remaining uncertainty and actual job results.
7. For an independent repair test add a third physical domain with spare capacity. Drain one owner and check the replacement receipt, verified bytes, job result and subsequent download before recording success. Two laptops alone cannot demonstrate replacement while one is missing.

```bash
# A, in another terminal
# Manual setup only. For guided setup use the path in step 1.
C="${C:-$HOME/.local/share/meshdrive-coordinator}"
GEN=replace-with-generation-uuid
python3 - "$C/state/metadata.db" "$GEN" <<'PY'
import sqlite3, sys, uuid
from pathlib import Path
with sqlite3.connect(Path(sys.argv[1]).as_uri()+"?mode=ro", uri=True) as db:
    for row in db.execute("""SELECT node_id, display_name, failure_domain, observation
      FROM durable_replicas JOIN storage_nodes USING(node_id) WHERE generation_id=?""",
      (str(uuid.UUID(sys.argv[2])),)):
        print(row)
PY
# Each computer, after setting GEN and STORE to its actual values
find "$STORE" -type f -name "$GEN.mchk" -print
```

For automated verification run `python3 deploy/demo.py --lan` after a locked debug build. It uses seven logical nodes on a private Docker bridge with IP SANs. It cannot satisfy the physical test.

## Platform limits

Native Fedora is the reference. Other Linux distributions require validation. Windows native is unsupported. TLS file handling imports Unix ownership and open flags, node capacity uses statvfs, and identity publication relies on filesystem locking, atomic operations and directory synchronization. The installed toolchain only targets Linux. No Windows build, runtime, filesystem durability or interoperability result is claimed.
