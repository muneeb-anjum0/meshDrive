# Install MeshDrive from source

Use [the quick start](onboarding.md) to connect the computers. Use [manual provisioning](two-laptops.md) for custom ports, separate service accounts, existing installations or externally managed certificates. The guided path is for a fresh installation on Fedora Linux with systemd. One ordinary user can run one instance of each role. The test platform was Fedora 45. Other distributions are unverified. Native Windows and mobile devices are unsupported. Docker labs are separate. There is no signed installer.

## Before installation

Use the same reviewed source revision on both computers. Work from its repository root as a regular user with a working user manager (`systemctl --user status`). Use a local, persistent, user-owned home with standard XDG locations. Check for existing data, services and port conflicts first. Never point a new cluster at existing chunk directories.

- Both roles need Python 3.11 or newer at /usr/bin/python3, OpenSSL 3 or 4, systemd, a C toolchain and rustup with the repository toolchain. On Fedora, an administrator can supply build prerequisites with `sudo dnf install gcc make cmake perl-core pkgconf-pkg-config openssl openssl-devel python3 git`. Install rustup through your trusted distribution channel. Run `rustup toolchain install 1.100.1` and check `cargo --version` in the checkout.
- The coordinator build also needs Node.js 24.22.3 or newer 24.x and npm. Check `node --version` and `npm --version`. Allow space for build outputs and network access to dependency registries. A storage-only laptop needs no Node.js or Docker.
- Use synchronized clocks, stable private addresses and a local filesystem supporting hard links, locking, atomic renames and durable writes. Avoid shared, cloud-synced and removable folders. Check the [network instructions](private-lan.md#networking) before allowing traffic.

## Install the chosen roles

On A run the following once.

```bash
python3 deploy/setup.py install coordinator
python3 deploy/setup.py init
python3 deploy/setup.py start coordinator
python3 deploy/setup.py status coordinator
```

Initialization creates a local signing authority, cluster key, TLS identity and remote RF2 configuration. Startup creates the database and admin token. Check readiness after startup. Use the exact [local console](https://127.0.0.1:9443/console/) address. Trust only the operator's CA in a dedicated browser profile. See [sign-in and approval](onboarding.md).

On every contributing computer, including A if it contributes, run the following.

```bash
python3 deploy/setup.py install node
python3 deploy/setup.py request
```

Continue with [authorization and activation](onboarding.md#authorize-on-a). The node cannot start until it has its certificate and verifier.

```mermaid
flowchart TD
    Source[Reviewed source and prerequisites] --> A[Install coordinator and CLI with locked Cargo build]
    A --> Web[Build locked web assets and install user unit]
    Web --> Init[Initialize private state and RF2]
    Init --> Console[Start local HTTPS console]
    Source --> B[Install node with locked Cargo build and user unit]
    B --> Select[Choose storage and confirm quota]
    Select --> Request[Create identity and signing request]
    Request --> Approval[Operator authorization]
    Approval --> Finish[Verify response and start node]
    Finish --> Registration[Review in Add device]
    Console --> Registration
```

## Files and custody

All paths are relative to the service account's home.

| Path | Purpose |
| --- | --- |
| `.local/lib/meshdrive/<role>` | Managed link to a versioned private build with daemon and preflight helper. The coordinator includes web assets and the meshdrive CLI. |
| `.config/systemd/user/meshdrive-<role>.service` | User unit installed from the guided templates |
| `.local/share/meshdrive/coordinator` | config.toml, master.key, TLS files, reviews, state/metadata.db, state/admin.token and state/credentials |
| `.local/share/meshdrive/authority/ca.key` | Operator signing key. Keep under separate offline custody between signing sessions. Return the original privately to this path for issuance. |
| `.local/share/meshdrive/node` | Device description, volume path, signing request, TLS key, certificates, verifier, config.toml and state/node.id |
| Selected directory | Contribution marker, daemon identity and encrypted storage |

These are private files protected by account permissions. The signing key starts on A in plaintext and is accessible to that user while present. Restrict its use to this cluster. Keep encrypted, consistent offline backups including metadata, keys, configuration and original identity files. Do not copy identities to create additional nodes. Loss of the master key can permanently prevent recovery. Leaf certificates last 90 days and the CA lasts 365 days. Schedule manual reissuance before expiry using the [manual procedure](two-laptops.md), retaining keys and UUIDs and verifying addresses. There is no automatic rotation or renewal.

## Service lifecycle

Examples below use node. Substitute coordinator for the other role.

```bash
python3 deploy/setup.py status node
journalctl --user -u meshdrive-node.service -n 40
python3 deploy/setup.py stop node
python3 deploy/setup.py start node
python3 deploy/setup.py restart node
```

Start and restart reload and enable the unit. Stop leaves it enabled. To stop across logins use `systemctl --user disable --now meshdrive-node.service`. A user unit runs under the user manager, normally after login. For unattended startup an administrator can enable lingering with `sudo loginctl enable-linger "$USER"` for the intended account. Check local policy, home availability, networking and mounts first. Encrypted homes may require login. Verify readiness and the same UUID after reboot. Closing a terminal leaves the unit running. Sleeping or powering down a laptop makes it unreachable.

```mermaid
flowchart LR
    Login[User manager starts] --> Check{Configuration and original volume available?}
    Check -->|Yes| Run[Start unprivileged daemon]
    Check -->|No| Wait[Restore mount or resolve conflict]
    Wait --> Retry[Retry after 15 seconds]
    Retry --> Check
    Run -->|Failure| Retry
    Run -->|Operator stop| Stopped[Stopped until start or next enabled login]
    Run -->|TLS readiness| Local[Local status]
    Local --> Observe[Check coordinator observations separately]
```

Preflight checks the configured path and contribution marker before startup. Stop before dismounting a disk. This guard cannot protect a live process from hot unplug. Status scans local payloads and estimates headroom before reservations. Actual placement depends on coordinator observations.

## Update and remove

Back up state consistently while stopped. From a reviewed compatible checkout run `python3 deploy/setup.py update node`, then `python3 deploy/setup.py restart node` and `python3 deploy/setup.py status node`. Check the original UUID, data and eligibility. Coordinate downtime and sign in again for coordinator updates. Builds switch a managed link and retain older releases. Existing units must match the template. Resolve changed units or incompatible data formats manually before updating. A failed build leaves the active link intact. Repeat install preserves the current release.

Before permanent removal drain, verify replacement and retire through the console. Run `python3 deploy/setup.py uninstall node` and type `uninstall`. This disables and stops the unit and removes its definition and current software. State, earlier releases, credentials and contributed files remain. Reinstall and start with the same state for temporary maintenance. Retired identities stay retired. Removing coordinator software stops cluster access. Never delete data to troubleshoot setup.
