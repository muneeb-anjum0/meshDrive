"""Local Fedora source installation and operator-mediated MeshDrive setup."""

import argparse
import fcntl
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import tomllib
import urllib.request
import uuid

HOME = Path.home()
BASE = HOME / ".local/share/meshdrive"
C, N = BASE / "coordinator", BASE / "node"
LIB = HOME / ".local/lib/meshdrive"
UNITS = HOME / ".config/systemd/user"
SOURCE = Path(__file__).resolve().parents[1]
RESERVE = 64 * 1024**2
ROLES = ("node", "coordinator")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def private(path):
    require(
        path.is_absolute()
        and path.resolve() == path
        and path.is_dir()
        and path.stat().st_uid == os.getuid()
        and not path.stat().st_mode & 0o077,
        f"Use a private user-owned directory without symlinks (0700): {path}",
    )


def save(path, value, replace=False):
    """Atomically publish a complete file. Existing secrets must match exactly."""
    data = value.encode() if isinstance(value, str) else value
    require(not path.is_symlink(), f"Unexpected link: {path}")
    if path.exists() and not replace:
        require(
            path.read_bytes() == data,
            f"Conflicting state at {path}. Restore the original.",
        )
        return
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        tmp.write(data)
        tmp.flush()
        os.fsync(tmp.fileno())
    try:
        if replace:
            os.replace(tmp.name, path)
        else:
            os.link(tmp.name, path)
    finally:
        Path(tmp.name).unlink(missing_ok=True)


def encoded(obj):
    return json.dumps(obj, sort_keys=True, indent=2) + "\n"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def run(*args, cwd=None):
    return subprocess.run(args, cwd=cwd, check=True, stdout=subprocess.PIPE).stdout


def crypto(*args):
    try:
        return subprocess.run(
            ["openssl", *args], check=True, capture_output=True
        ).stdout
    except subprocess.CalledProcessError:
        raise ValueError(
            f"OpenSSL {args[0]} failed. Check the request, certificate, address and original signing key."
        ) from None


def prerequisites(build=False, web=False):
    tools = ["openssl", "systemctl"]
    if build:
        tools += ["cargo", "rustc", "cc"] + (["node", "npm"] if web else [])
    for tool in tools:
        require(shutil.which(tool), f"Missing {tool}. See docs/deployment/install.md")
    require(
        crypto("version").startswith((b"OpenSSL 3.", b"OpenSSL 4.")),
        "OpenSSL 3 or 4 is required.",
    )
    if web:
        version = tuple(
            map(
                int,
                run("node", "--version").decode().strip().removeprefix("v").split("."),
            )
        )
        require((24, 22, 3) <= version < (25,), "Use Node.js 24.22.3 or later 24.x.")


def unit_name(role):
    return f"meshdrive-{role}.service"


def install(role, update=False):
    """Stage immutable releases, then switch a single managed link."""
    prerequisites(True, role == "coordinator")
    pointer = LIB / role
    unit = UNITS / unit_name(role)
    template = SOURCE / "deploy" / ("guided-" + unit_name(role))
    LIB.mkdir(parents=True, exist_ok=True)
    private(LIB)
    UNITS.mkdir(parents=True, exist_ok=True)
    if unit.exists() or unit.is_symlink():
        require(
            not unit.is_symlink() and unit.read_bytes() == template.read_bytes(),
            f"Existing unrelated or modified unit at {unit}. Use the manual guide.",
        )
    if pointer.exists() or pointer.is_symlink():
        require(
            pointer.is_symlink()
            and pointer.resolve().parent == LIB
            and (pointer / ".installed").read_text() == role,
            "Unexpected installation path.",
        )
        if not update:
            save(unit, template.read_bytes())
            print(
                "Already installed. Configuration preserved. Use update for a compatible build."
            )
            return
    else:
        require(not update, "Run install first.")
    command = ["cargo", "build", "--release", "--locked", "-p", "meshdrive-" + role]
    if role == "coordinator":
        command.extend(["-p", "meshdrive-cli"])
    subprocess.run(command, cwd=SOURCE, check=True)
    if role == "coordinator":
        web = SOURCE / "apps/web"
        for args in (["npm", "ci"], ["npm", "run", "build"]):
            subprocess.run(args, cwd=web, check=True)
    release = Path(tempfile.mkdtemp(dir=LIB, prefix=role + "-"))
    target = Path(os.environ.get("CARGO_TARGET_DIR", SOURCE / "target")) / "release"
    shutil.copy2(target / ("meshdrive-" + role), release / "daemon")
    shutil.copy2(__file__, release / "setup.py")
    if role == "coordinator":
        shutil.copy2(target / "meshdrive", release / "meshdrive")
        shutil.copytree(web / "dist", release / "web")
    save(release / ".installed", role)
    save(unit, template.read_bytes())
    link = LIB / (".next-" + uuid.uuid4().hex)
    link.symlink_to(release)
    os.replace(link, pointer)
    print(f"Installed {pointer} and {unit}. Reload user units before starting.")


def key_and_request(folder, name):
    key = folder / "server.key"
    if not key.exists():
        save(
            key,
            crypto(
                "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256"
            ),
        )
    return crypto("req", "-new", "-key", key, "-subj", "/CN=" + name)


def sign(csr, ip):
    with tempfile.TemporaryDirectory(dir=C) as tmp:
        work = Path(tmp)
        save(work / "request", csr)
        save(
            work / "extensions",
            f"subjectAltName=IP:{ip}\nauthorityKeyIdentifier=keyid:always\nsubjectKeyIdentifier=hash\nextendedKeyUsage=serverAuth\n"
            "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n",
        )
        return crypto(
            "x509",
            "-req",
            "-in",
            work / "request",
            "-CA",
            C / "ca.pem",
            "-CAkey",
            BASE / "authority/ca.key",
            "-set_serial",
            str(secrets.randbits(128) + 1),
            "-days",
            "90",
            "-extfile",
            work / "extensions",
        )


def address(value):
    ip = ipaddress.IPv4Address(value)
    require(
        str(ip) == value
        and (
            ip.is_loopback
            or any(
                ip in ipaddress.ip_network(net)
                for net in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")
            )
        ),
        "Use a reserved private IPv4 address or loopback for local storage.",
    )
    return ip


def setting(key, value):
    return f"{key}={json.dumps(str(value), ensure_ascii=False)}\n"


def initialize():
    require(
        (LIB / "coordinator/web/index.html").is_file(), "Install coordinator first."
    )
    if C.exists():
        private(C)
        require(
            (C / "config.toml").is_file() and (C / "master.key").stat().st_size == 32,
            "Incomplete coordinator. Restore original configuration and keys.",
        )
        print("Existing coordinator preserved.")
    else:
        authority = BASE / "authority"
        authority.mkdir(exist_ok=True)
        private(authority)
        key = authority / "ca.key"
        if not key.exists():
            save(
                key,
                crypto(
                    "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256"
                ),
            )
        with tempfile.TemporaryDirectory(dir=BASE) as tmp:
            stage = Path(tmp)
            (stage / "state/credentials").mkdir(parents=True)
            (stage / "reviews").mkdir()
            run(LIB / "coordinator/daemon", "init-key", stage / "master.key")
            save(
                stage / "ca.pem",
                crypto(
                    "req",
                    "-x509",
                    "-key",
                    key,
                    "-days",
                    "365",
                    "-subj",
                    "/CN=MeshDrive-Operator",
                    "-addext",
                    "basicConstraints=critical,CA:TRUE",
                    "-addext",
                    "subjectKeyIdentifier=hash",
                    "-addext",
                    "keyUsage=critical,keyCertSign,cRLSign",
                ),
            )
            csr = key_and_request(stage, "coordinator")
            save(stage / "request.csr", csr)
            save(
                stage / "extensions",
                "subjectAltName=IP:127.0.0.1\nauthorityKeyIdentifier=keyid:always\nsubjectKeyIdentifier=hash\nextendedKeyUsage=serverAuth\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n",
            )
            save(
                stage / "server.pem",
                crypto(
                    "x509",
                    "-req",
                    "-in",
                    stage / "request.csr",
                    "-CA",
                    stage / "ca.pem",
                    "-CAkey",
                    key,
                    "-days",
                    "90",
                    "-set_serial",
                    str(secrets.randbits(128) + 1),
                    "-extfile",
                    stage / "extensions",
                ),
            )
            cfg = (
                'bind_addr="127.0.0.1:9443"\nstorage_mode="remote_cluster"\ndevelopment_mode=false\n'
                "default_replication_factor=2\nlan_node_endpoints=[]\n"
                + setting("state_dir", C / "state")
                + setting("payload_dir", C / "unused")
                + setting("master_key_file", C / "master.key")
                + setting("node_ca_file", C / "ca.pem")
                + "[tls]\n"
                + setting("certificate", C / "server.pem")
                + setting("private_key", C / "server.key")
                + "[web]\n"
                + setting("root", LIB / "coordinator/web")
                + 'origin="https://127.0.0.1:9443"\n'
            )
            tomllib.loads(cfg)
            save(stage / "config.toml", cfg)
            stage.rename(C)
    print(f"RF2 · {C}/state · master.key in {C} · web in {LIB}/coordinator/web")
    print(f"Trust {C}/ca.pem. After startup use {C}/state/admin.token locally.")
    print(
        "Start with python3 deploy/setup.py start coordinator then open https://127.0.0.1:9443/console/"
    )


def validate_device(info):
    require(
        isinstance(info, dict) and set(info) == {"id", "name", "domain", "ip", "quota"},
        "Invalid device fields.",
    )
    identity = uuid.UUID(info["id"])
    require(identity.version == 4 and str(identity) == info["id"], "Invalid node ID.")
    require(
        isinstance(info["name"], str)
        and info["name"].isprintable()
        and 0 < len(info["name"].strip().encode()) <= 128,
        "Use a printable device name up to 128 bytes.",
    )
    require(
        re.fullmatch(r"[a-zA-Z0-9_.-]{1,64}", info["domain"]),
        "Use a short domain such as laptop-a.",
    )
    require(
        type(info["quota"]) is int and 0 < info["quota"] < 2**53,
        "Quota must be positive and representable.",
    )
    return address(info["ip"])


def storage(path, identity, fresh=False):
    private(path)
    marker = path / ".meshdrive-contribution"
    if fresh:
        require(
            os.access(path, os.W_OK | os.X_OK),
            "Storage must be writable and searchable.",
        )
        require(
            not any(path.iterdir()),
            "Choose an empty dedicated directory. Existing storage cannot be adopted.",
        )
    else:
        require(
            marker.is_file()
            and not marker.is_symlink()
            and marker.read_text() == identity,
            "Storage marker unavailable or changed. Restore the original mount.",
        )
        for file in [path / ".meshdrive-node-id", N / "state/node.id"]:
            if file.exists():
                require(
                    file.read_text().strip() == identity,
                    "Persistent identity conflict.",
                )
    with tempfile.TemporaryDirectory(dir=path) as scratch:
        probe = Path(scratch) / "probe"
        probe.touch()
        os.link(probe, Path(scratch) / "linked")
    return shutil.disk_usage(path).free


def request(refresh=False):
    require((LIB / "node/daemon").is_file(), "Install node first.")
    if not N.exists():
        name = input("Computer name: ").strip()
        domain = input("Physical domain (e.g. laptop-b): ").strip()
        ip = input("Reserved IPv4 (127.0.0.1 for a local node): ").strip()
        gb = int(input("Contribution quota in decimal GB (e.g. 50, 100, 300): "))
        device = dict(
            name=name, domain=domain, ip=ip, quota=gb * 10**9, id=str(uuid.uuid4())
        )
        validate_device(device)
        path = Path(
            input("Absolute path to an empty private storage directory: ")
        ).expanduser()
        require(
            path.is_absolute()
            and path.resolve() == path
            and not path.is_relative_to(BASE)
            and not path.is_relative_to(LIB)
            and not BASE.is_relative_to(path),
            "Choose an absolute dedicated storage path outside MeshDrive state.",
        )
        if not path.exists():
            path.mkdir(mode=0o700)
        free = storage(path, device["id"], True)
        require(free > RESERVE, "Insufficient space after the 64 MiB safety reserve.")
        print(
            f"{free-RESERVE:,} bytes available after reserve · {free:,} bytes free · 64 MiB safety floor · {gb} GB quota, no preallocation."
        )
        if free - RESERVE < device["quota"]:
            print(
                "Quota exceeds current free space. Only available space can be allocated."
            )
        require(
            input("Use this volume and identity? Type yes: ") == "yes",
            "Cancelled before setup.",
        )
        with tempfile.TemporaryDirectory(dir=BASE) as tmp:
            stage = Path(tmp)
            save(stage / "device.json", encoded(device))
            save(stage / "volume", str(path))
            save(stage / "request.csr", key_and_request(stage, device["id"]))
            stage.rename(N)
    private(N)
    info = json.loads((N / "device.json").read_text())
    validate_device(info)
    path = Path((N / "volume").read_text())
    if (
        not (N / "request.json").exists()
        and not (path / ".meshdrive-contribution").exists()
    ):
        storage(path, info["id"], True)
        save(path / ".meshdrive-contribution", info["id"])
    storage(path, info["id"])
    target = N / "request.json"
    if (N / "config.toml").exists():
        print("Already configured. Use status node. Identity preserved.")
        return
    if refresh or not target.exists():
        save(
            target,
            encoded(
                dict(
                    device=info,
                    csr=(N / "request.csr").read_text(),
                    created=time.time(),
                )
            ),
            True,
        )
    print(f"Send only {target} to the administrator. Compare SHA-256 independently:")
    print(digest(target.read_bytes()))


def checked_file(path, fingerprint):
    require(
        path.is_file() and path.stat().st_size <= 32768, "Expected a small setup file."
    )
    data = path.read_bytes()
    require(
        digest(data) == fingerprint,
        "Fingerprint mismatch. Confirm directly with the other operator.",
    )
    return json.loads(data)


def review(path, fingerprint, reject):
    private(C)
    obj = checked_file(path, fingerprint)
    info = obj["device"]
    ip = validate_device(info)
    record = C / "reviews" / fingerprint
    if not (record / "approved").exists():
        require(
            type(obj["created"]) in (int, float)
            and 0 <= time.time() - obj["created"] < 86400,
            "Expired or future request. Check clocks and run request --refresh on the node.",
        )
    require(
        not (record / "cancelled").exists(),
        "Request cancelled. Use a refreshed request.",
    )
    ident = info["id"]
    endpoint = f"{ip}:9444"
    credential = C / "state/credentials" / ident
    print(
        f"{info['name']} · {ident} · {info['domain']} · {endpoint} · {info['quota']:,} bytes"
    )
    if reject:
        require(
            not (record / "approved").exists(),
            "Already provisioned. Decline registration in the console.",
        )
        record.mkdir(exist_ok=True)
        save(record / "cancelled", "cancelled")
        print("Request cancelled. No enrollment submitted.")
        return
    if not (record / "approved").exists():
        require(
            not credential.exists(),
            "Identity already provisioned. Recover the original response.",
        )
        require(
            input("Authorize the verified node by typing its exact IP: ") == str(ip),
            "Cancelled.",
        )
        record.mkdir(exist_ok=True)
        save(record / "approved", ident)
    reply = record / "response.json"
    if not reply.exists():
        cert = sign(obj["csr"], ip)
        if not credential.exists():
            save(credential, secrets.token_hex(32))
        token = credential.read_bytes()
        save(
            reply,
            encoded(
                dict(
                    id=ident,
                    ca=(C / "ca.pem").read_text(),
                    cert=cert.decode(),
                    verifier=digest(token),
                )
            ),
        )

    config = C / "config.toml"
    content = config.read_text()
    allowed = tomllib.loads(content)["lan_node_endpoints"]
    if not ip.is_loopback and endpoint not in allowed:
        original = "lan_node_endpoints=" + json.dumps(allowed)
        require(
            content.count(original) == 1,
            "Custom coordinator config. Add the endpoint manually.",
        )
        content = content.replace(
            original, "lan_node_endpoints=" + json.dumps(allowed + [endpoint])
        )
        tomllib.loads(content)
        save(config, content, True)
    print(
        f"Return {reply} privately and compare SHA-256 independently:\n{digest(reply.read_bytes())}"
    )
    print(
        "Restart coordinator to load changes. Sign in again. Review these public fields in Add device:"
    )
    print(
        encoded(
            dict(
                expected_node_id=ident,
                display_name=info["name"],
                endpoint_url="https://" + endpoint,
                failure_domain=info["domain"],
                outbound_credential_ref=str(credential),
                quota_bytes=info["quota"],
            )
        )
    )


def finish(path, fingerprint):
    private(N)
    obj = checked_file(path, fingerprint)
    info = json.loads((N / "device.json").read_text())
    ip = validate_device(info)
    require(obj["id"] == info["id"], "Response belongs to another node.")
    require(re.fullmatch("[a-f0-9]{64}", obj["verifier"]), "Invalid verifier.")
    volume = Path((N / "volume").read_text())
    storage(volume, info["id"])
    with tempfile.TemporaryDirectory(dir=N) as tmp:
        work = Path(tmp)
        save(work / "ca.pem", obj["ca"])
        save(work / "server.pem", obj["cert"])
        crypto(
            "verify",
            "-purpose",
            "sslserver",
            "-CAfile",
            work / "ca.pem",
            "-verify_ip",
            str(ip),
            work / "server.pem",
        )
        require(
            crypto("x509", "-in", work / "server.pem", "-pubkey", "-noout")
            == crypto("pkey", "-in", N / "server.key", "-pubout"),
            "Wrong node public key.",
        )
    cfg = (
        setting("bind_addr", f"{ip}:9444")
        + setting("state_dir", N / "state")
        + setting("storage_root", volume)
        + setting("node_name", info["name"])
        + setting("expected_node_id", info["id"])
        + setting("credential_verifier_file", N / "verifier")
        + f'private_lan={str(not ip.is_loopback).lower()}\ndevelopment_mode=false\nquota_bytes={info["quota"]}\n'
        + "[tls]\n"
        + setting("certificate", N / "server.pem")
        + setting("private_key", N / "server.key")
    )
    tomllib.loads(cfg)
    for file, key in (
        ("ca.pem", "ca"),
        ("server.pem", "cert"),
        ("verifier", "verifier"),
    ):
        save(N / file, obj[key])
    save(N / "config.toml", cfg)
    print(
        "Configured. Run python3 deploy/setup.py start node. Registration still requires console approval."
    )


def preflight(role):
    folder = BASE / role
    private(folder)
    config = tomllib.loads((folder / "config.toml").read_text())
    if role == "node":
        require(
            str(config["storage_root"]) == (N / "volume").read_text(),
            "Configured volume changed.",
        )
        storage(Path(config["storage_root"]), config["expected_node_id"])
    return config


def status(role):
    folder = BASE / role
    service = subprocess.run(
        ["systemctl", "--user", "is-active", unit_name(role)],
        capture_output=True,
        text=True,
    )
    print("User service:", service.stdout.strip() or "unknown")
    if not (folder / "config.toml").exists():
        request_file = folder / "request.json"
        if request_file.exists():
            age = time.time() - json.loads(request_file.read_text())["created"]
            print(
                "Local request awaiting a response. Confirm approval separately."
                if 0 <= age < 86400
                else "Signing window closed or clock mismatch. Check for an issued response before refreshing."
            )
        else:
            print("No completed setup")
        return
    config = preflight(role)
    url = "https://" + config["bind_addr"]
    print("Endpoint:", url)
    if role == "node":
        volume = Path(config["storage_root"])
        print(config["node_name"], config["expected_node_id"], volume)
        print(
            "Quota bytes:",
            config["quota_bytes"],
            "Filesystem free bytes:",
            shutil.disk_usage(volume).free,
        )
        payloads = (
            volume / "chunks" if (volume / "chunks").is_dir() else volume / "payloads"
        )
        used = sum(
            f.stat().st_size for f in payloads.rglob("*.mchk") if not f.is_symlink()
        )
        print("Managed .mchk bytes (local scan):", used)
        print(
            "Local headroom estimate before reservations (bytes):",
            max(
                0,
                min(
                    config["quota_bytes"] - used,
                    shutil.disk_usage(volume).free - RESERVE,
                ),
            ),
        )
        print(
            "Check the coordinator for enrollment, reservations and eligible capacity."
        )
    tls = ssl.create_default_context(cafile=str(folder / "ca.pem"))
    client = urllib.request.build_opener(
        urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=tls)
    )
    with client.open(url + "/ready", timeout=5) as response:
        print("Local readiness:", json.load(response)["ready"])


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)
    for name in (
        "install",
        "update",
        "start",
        "restart",
        "stop",
        "status",
        "preflight",
        "uninstall",
    ):
        sub.add_parser(name).add_argument("role", choices=ROLES)
    sub.add_parser("init")
    sub.add_parser("request").add_argument("--refresh", action="store_true")
    for name in ("approve", "reject", "finish"):
        cmd = sub.add_parser(name)
        cmd.add_argument("file", type=Path)
        cmd.add_argument("fingerprint", help="SHA-256 confirmed independently")
    args = parser.parse_args()
    require(
        sys.platform == "linux" and os.getuid() != 0,
        "Use an ordinary Fedora user account.",
    )
    BASE.mkdir(parents=True, exist_ok=True)
    private(BASE)
    if args.cmd == "preflight":
        preflight(args.role)
        return
    with (BASE / ".setup.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if args.cmd in ("install", "update"):
            install(args.role, args.cmd == "update")
        elif args.cmd == "init":
            initialize()
        elif args.cmd == "request":
            request(args.refresh)
        elif args.cmd in ("approve", "reject"):
            review(args.file, args.fingerprint, args.cmd == "reject")
        elif args.cmd == "finish":
            finish(args.file, args.fingerprint)
        elif args.cmd == "status":
            status(args.role)
        else:
            role = args.role
            unit = UNITS / unit_name(role)
            pointer = LIB / role
            require(
                pointer.is_symlink()
                and pointer.resolve().parent == LIB
                and (pointer / ".installed").read_text() == role,
                "Run install first.",
            )
            require(
                not unit.is_symlink()
                and unit.read_bytes()
                == (SOURCE / "deploy" / ("guided-" + unit.name)).read_bytes(),
                "User unit missing or modified. Check installation.",
            )
            system = ["systemctl", "--user"]
            if args.cmd == "uninstall":
                require(
                    input(f"Remove {role} software, preserving state? Type uninstall: ")
                    == "uninstall",
                    "Cancelled.",
                )
                run(*system, "disable", "--now", unit.name)
                release = pointer.resolve()
                pointer.unlink()
                unit.unlink()
                shutil.rmtree(release)
                run(*system, "daemon-reload")
                print(
                    "Service and current software removed. Data, previous builds and keys retained."
                )
            elif args.cmd == "stop":
                run(*system, "stop", unit.name)
            else:
                preflight(role)
                run(*system, "daemon-reload")
                run(*system, "enable", unit.name)
                run(*system, args.cmd, unit.name)
                print(
                    "Start requested. Check status",
                    role,
                    "and journalctl --user -u",
                    unit.name,
                )


if __name__ == "__main__":
    try:
        main()
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        AttributeError,
        EOFError,
        subprocess.CalledProcessError,
    ) as error:
        print(f"Setup stopped: {error}", file=sys.stderr)
        sys.exit(1)
