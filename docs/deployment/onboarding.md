# Connect two Fedora computers

Use A as the always-on coordinator. Give A and B one storage node each for two copies. A coordinator alone contributes no storage. The workflow has been exercised on a single Fedora host. Check [physical acceptance](private-lan.md#physical-acceptance) separately before relying on two laptops.

## Start on A

Follow the [prerequisites](install.md#before-installation) on both machines. Run all commands from the same reviewed checkout revision. For a fresh coordinator run these once.

```bash
python3 deploy/setup.py install coordinator
python3 deploy/setup.py init
python3 deploy/setup.py start coordinator
python3 deploy/setup.py status coordinator
```

In a dedicated browser profile on A import `~/.local/share/meshdrive/coordinator/ca.pem` as a trusted website authority. For Firefox use Settings → Privacy & Security → Certificates → View Certificates → Authorities → Import. Verify the file comes from this installation. Open [the local console](https://127.0.0.1:9443/console/) and enter the token from the private local file `~/.local/share/meshdrive/coordinator/state/admin.token`. Never share it, put it in a URL or transfer it to B. Use the exact origin shown. Do not bypass certificate warnings.

## Request storage on B

Reserve B's private IPv4 address. Allow inbound TCP 9444 only from A on the [trusted LAN](private-lan.md#networking). A makes the connection. Leave 9443 on loopback. Repeat this same request and approval cycle on A for its own node using 127.0.0.1, a separate directory and domain, without a firewall change or file transfer.

```bash
python3 deploy/setup.py install node
python3 deploy/setup.py request
```

Enter a name, physical domain (for example laptop-b), reserved IPv4 address, whole decimal GB such as 100 or 300, and an absolute path such as `/home/alex/meshdrive-storage`. Choose an empty private directory owned by you with mode 0700 or a new directory under an existing parent. Keep the same label for processes on one physical computer. Review the free bytes after the 64 MiB reserve. Choose less than that and leave room for the OS. A quota limits usage without reserving or preallocating space. Type `yes` to continue.

Transfer only `~/.local/share/meshdrive/node/request.json` to A over an authenticated confidential channel such as SSH with verified host keys or hand-delivered encrypted media. Confirm the printed SHA-256 directly with the operator via a separate trusted channel. Keep the file unchanged. A hash alone cannot identify a person.

## Authorize on A

Use the received path and independently confirmed 64-character hash in place of the two arguments below. Check the proposed name, UUID, domain, quota and IP with the operator. Type the exact IP only if authorized. Ensure the original operator CA key is available for signing.

```bash
python3 deploy/setup.py approve /path/to/request.json REQUEST_SHA256
python3 deploy/setup.py restart coordinator
```

Keep the **public registration JSON** printed at the end for the console. Return only the indicated private response.json to B through the confidential channel. Confirm its printed SHA-256 independently. Restart loads the exact new LAN address and invalidates existing sessions. For a local loopback node no allowlist restart is necessary. No device has been registered yet.

## Finish on B

```bash
python3 deploy/setup.py finish /path/to/response.json RESPONSE_SHA256
python3 deploy/setup.py start node
python3 deploy/setup.py status node
```

Check the same UUID and local readiness. Remove transient transfer copies securely. Keep persistent state and the original review on A private for recovery.

## Approve in the console on A

1. Sign in again. Choose **Add storage node** on first run or **Storage nodes → Add device**.
2. Choose **Enter device details**. Paste only the public registration JSON. Never paste either transfer file, token, verifier or key.
3. Select **Review device**. Verify the UUID, endpoint, domain, requested quota and credential path. Check the confirmation box and select **Approve registration**.
4. Wait for **Registered** and check the returned UUID, actual quota, health and placement. Open the node details and refresh Overview. Only eligible space counts toward new placements. Resolve discrepancies before using the pool.
5. Once two distinct eligible nodes have enough space, choose **Files → Upload files**, select a small test file and choose **Start upload**. Download and compare it. Inspect the manifest and owners using the [acceptance checklist](private-lan.md#physical-acceptance). Two 100 GB nodes give 200 GB raw and at most about 100 GB at RF2 before overhead. The console uses binary GiB.

```mermaid
sequenceDiagram
    participant B as Storage operator
    participant A as Coordinator operator
    participant C as Local console and coordinator
    B->>B: Generate UUID, private key and CSR
    B->>A: Request via trusted channel and independent fingerprint
    A->>A: Verify and authorize exact address
    A->>B: Signed certificate, CA and verifier with separate fingerprint
    B->>B: Verify key and IP, then start node
    A->>C: Sign in and approve public fields
    C->>B: Authenticated TLS identity and capacity check
    B-->>C: Actual identity and observation
    C-->>A: Registration result and placement status
```

## Recover or cancel

```mermaid
flowchart TD
    Draft[Local request] --> Review{Decision within 24 hours}
    Review -->|Reject or expire| Refresh[Refresh with same key and UUID]
    Refresh --> Draft
    Review -->|Authorize| Signed[Private response on A]
    Signed -->|Interrupted| Resume[Repeat with original files]
    Resume --> Signed
    Signed --> Ready[Configured and running]
    Ready -->|Cancel dialog| Ready
    Ready -->|Approve| Check{Registration observed?}
    Check -->|Unknown| List[Refresh and check UUID before retry]
    List --> Check
    Check -->|Yes| Registered[Registered]
    Registered -->|Health and space permit| Eligible[Eligible for placement]
```

- Cancel before local confirmation or use `python3 deploy/setup.py reject /path/to/request.json REQUEST_SHA256` on A before issuance. An unsigned request expires after 24 hours. Check clocks. Run `python3 deploy/setup.py request --refresh` on B and compare the new hash. Refresh does not revoke an earlier request. Reject an unwanted pending copy separately.
- After interruption repeat the same command. Repeat request preserves the selected volume and identity. Repeat approve on the identical authorized file recovers its response and public fields. Repeat finish with the same response. Restore missing original files from trusted backups. Never regenerate keys to fix a mismatch.
- Cancel in the browser to discard the draft. This cannot revoke issued certificates or remove allowlist entries. For abandoned provisioning restrict access, review credentials and remove unused endpoints under operator control. For a duplicate or an unknown outcome, sign back in and look up the UUID first. Do not retry a mutation blindly.
- If readiness fails, check the service journal, disk mount and permissions, free space, clock, IP reservation and port conflicts. For registration errors also check firewall scope, certificates, credentials and whether A loaded the new allowlist. A sleeping node can be registered and unavailable. See [service operations](install.md#service-lifecycle).
