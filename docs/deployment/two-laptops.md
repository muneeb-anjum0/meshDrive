# Two Fedora laptops

Use **new, empty directories** and disposable data for this acceptance test. A runs the coordinator, console and first node. B runs the second node. Use the same Phase 9.3 source on both. This is a fresh native cluster. It does not migrate the Compose demo. The [operator guide](private-lan.md) explains trust, placement, renewal and failure testing.

Reserve B's private IPv4 address on a trusted network. The example uses `192.168.1.22`. Replace it everywhere with B's real address. Restrict inbound TCP 9444 on B to A's LAN address before starting B. Keep A's services on loopback. Use a private, authenticated transfer method such as SSH with verified host keys for the files below. Run setup as an ordinary user with a persistent home directory. Run each block from the repository root in Bash. Stop on any error.

## Both computers

Install the [build prerequisites](../development/environment.md), OpenSSL 3 and Python 3.11+. Use the repository Rust toolchain. A also needs Node 24 and npm 11. The supplied user service expects the following paths. Choose a different deployment if those paths are already occupied.

```bash
umask 077
cargo build --release --locked -p meshdrive-node
install -d "$HOME/.local/bin" "$HOME/.config/systemd/user" "$HOME/.local/share"
install -m 755 target/release/meshdrive-node "$HOME/.local/bin/"
install -m 644 deploy/meshdrive-node.service "$HOME/.config/systemd/user/"
N="$HOME/.local/share/meshdrive-node"
mkdir -m 700 "$N"
cat /proc/sys/kernel/random/uuid > "$N/id"
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -noenc \
  -keyout "$N/server.key" -out "$N/node.csr" -subj "/CN=$(cat "$N/id")"
```

Keep the private key on its own laptop. On A create the coordinator directory before transferring B's files.

## A only, manual provisioning

```bash
umask 077
C="$HOME/.local/share/meshdrive-coordinator"
mkdir -m 700 "$C"
mkdir -p "$C/state/credentials" "$C/a" "$C/b"
cp "$N/id" "$N/node.csr" "$C/a/"
cargo build --release --workspace --locked
(cd apps/web && npm ci && npm run build)
cp -r apps/web/dist "$C/web"
target/release/meshdrive-coordinator init-key "$C/master.key"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -noenc \
  -days 365 -subj /CN=MeshDrive-LAN-CA -keyout "$C/ca.key" -out "$C/ca.pem" \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -noenc \
  -keyout "$C/server.key" -out "$C/coordinator.csr" -subj /CN=coordinator
```

On **B**, transfer only the request and UUID to A. Substitute your SSH destination.

```bash
scp "$N/id" "$N/node.csr" user@laptop-a:.local/share/meshdrive-coordinator/b/
```

On **A**, verify B's UUID and CSR fingerprint against B directly. For example, compare `sha256sum "$N/node.csr"` on B with `sha256sum "$C/b/node.csr"` on A. Sign each approved CSR manually. The function fixes the SAN and does not copy requested extensions.

```bash
B_IP=192.168.1.22
sign_meshdrive_request() {
  printf 'subjectAltName=IP:%s\nextendedKeyUsage=serverAuth\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n' "$1" > "$C/extensions"
  openssl x509 -req -in "$2" -CA "$C/ca.pem" -CAkey "$C/ca.key" \
    -CAcreateserial -days 90 -extfile "$C/extensions" -out "$3"
}
sign_meshdrive_request 127.0.0.1 "$C/coordinator.csr" "$C/server.pem"
sign_meshdrive_request 127.0.0.1 "$C/a/node.csr" "$C/a/server.pem"
sign_meshdrive_request "$B_IP" "$C/b/node.csr" "$C/b/server.pem"
python3 - "$C" <<'PY'
from pathlib import Path
import hashlib, secrets, sys, uuid
root = Path(sys.argv[1])
for label in ("a", "b"):
    folder = root / label
    identity = uuid.UUID((folder / "id").read_text().strip())
    assert identity.version == 4
    credential = root / "state/credentials" / str(identity)
    token = secrets.token_hex(32)
    with credential.open("x") as out:
        out.write(token)
    with (folder / "verifier").open("x") as out:
        out.write(hashlib.sha256(token.encode("ascii")).hexdigest())
    print(label, identity, credential)
PY
cp "$C/a/server.pem" "$C/a/verifier" "$C/ca.pem" "$N/"
scp "$C/b/server.pem" "$C/b/verifier" "$C/ca.pem" user@laptop-b:.local/share/meshdrive-node/
```

Keep the two printed registration references for A's console. Move the CA signing key into protected offline custody. Do not copy the coordinator directory to B. Verify the public CA fingerprint on both computers using `openssl x509 -in "$N/ca.pem" -noout -fingerprint -sha256`.

## Start a storage node on each computer

On **A** set `IP=127.0.0.1`, `LAN=false` and `NAME=laptop-a`. On **B** set `IP=192.168.1.22`, `LAN=true` and `NAME=laptop-b`. Then run this block on both. Pick a new empty, persistent directory and a suitable quota. The example caps managed storage at 300 decimal GB per laptop.

```bash
umask 077
N="$HOME/.local/share/meshdrive-node"
STORE="$HOME/meshdrive-storage"
mkdir -m 700 "$STORE"
chmod 600 "$N/server.key" "$N/verifier"
cat > "$N/config.toml" <<TOML
bind_addr="$IP:9444"
private_lan=$LAN
development_mode=false
state_dir="$N/state"
storage_root="$STORE"
quota_bytes=300000000000
node_name="$NAME"
expected_node_id="$(cat "$N/id")"
credential_verifier_file="$N/verifier"
[tls]
certificate="$N/server.pem"
private_key="$N/server.key"
TOML
systemctl --user daemon-reload
systemctl --user enable --now meshdrive-node.service
systemctl --user status meshdrive-node.service --no-pager
curl --noproxy '*' --cacert "$N/ca.pem" "https://$IP:9444/ready"
```

For startup before login, arrange user lingering with the computer owner using `loginctl enable-linger "$USER"`. Confirm the home and storage volumes are mounted at startup. An encrypted home unlocked at login can prevent unattended startup.

## Start the coordinator on A

```bash
curl --noproxy '*' --cacert "$C/ca.pem" "https://$B_IP:9444/ready"
cat > "$C/config.toml" <<TOML
bind_addr="127.0.0.1:9443"
state_dir="$C/state"
payload_dir="$C/unused"
storage_mode="remote_cluster"
development_mode=false
master_key_file="$C/master.key"
node_ca_file="$C/ca.pem"
default_replication_factor=2
lan_node_endpoints=["$B_IP:9444"]
[tls]
certificate="$C/server.pem"
private_key="$C/server.key"
[web]
root="$C/web"
origin="https://127.0.0.1:9443"
TOML
target/release/meshdrive-coordinator "$C/config.toml"
```

Leave the coordinator running. On A trust only the verified public CA in a dedicated browser profile. Open [the local console](https://127.0.0.1:9443/console/). Sign in with the token generated in `$HOME/.local/share/meshdrive-coordinator/state/admin.token`. Do not save it in browser autofill.

Open **Storage nodes → Add device → Enter device details** for each node. Select **Enter manually for an existing installation**. Enter the corresponding UUID, display name, HTTPS endpoint, failure domain and absolute credential path printed on A. The path ends in `state/credentials/<UUID>`. Enter the path, never its contents. Select **Review device**, confirm the identity and choose **Approve registration**.

| Computer | Name and domain | Endpoint |
| --- | --- | --- |
| A | laptop-a | `https://127.0.0.1:9444` |
| B | laptop-b | `https://192.168.1.22:9444` |

Refresh until both are healthy, active and eligible with positive space. Upload a small disposable file with RF2, open its manifest and complete the [hardware acceptance procedure](private-lan.md#physical-acceptance). Two healthy rows alone do not prove physical replication.
