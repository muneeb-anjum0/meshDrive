"""Run from workspace root after cargo build --workspace --locked."""
import argparse
import hashlib, http.client, json, os, secrets, shutil, socket, sqlite3
import subprocess as sp
import tempfile, time, urllib.request, urllib.error, uuid
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--docker", action="store_true")
parser.add_argument("--cluster", type=Path, help="provision Compose in a new directory and leave it running")
parser.add_argument("--rf1", action="store_true", help="exercise historical single-copy mode")
args = parser.parse_args()
rf = 1 if args.rf1 else 2
docker = args.docker or bool(args.cluster)
if not __debug__:
    parser.error("smoke checks require assertions")
os.umask(0o077)
services = ["c", "node1", "node2", "node3"]
processes = {}
ids = {n: str(uuid.uuid4()) for n in services[1:]}
admin = secrets.token_hex(32)
ports = {}
# Hold all four allocations until distinct ephemeral ports have been selected.
from contextlib import ExitStack
with ExitStack() as sockets:
    for name in services:
        sock = sockets.enter_context(socket.socket())
        sock.bind(("127.0.0.1", 0))
        ports[name] = sock.getsockname()[1]

def compose(*args):
    sp.run(["docker", "compose", *args], cwd=root, check=True, timeout=150)

def prepare():
    for n in services:
        folder = root / n
        folder.mkdir()
        base = Path("/data") if docker else folder
        bind = "0.0.0.0:9000" if docker else f"127.0.0.1:{ports[n]}"
        config = f'''state_dir="{base}/state"
bind_addr="{bind}"
development_mode=true
allow_docker_network_bind={str(docker).lower()}
'''
        if n == "c":
            config += f'''payload_dir="{base}/unused"
admin_token="{admin}"
storage_mode="remote_cluster"
default_replication_factor={rf}
allow_docker_node_endpoints={str(docker).lower()}
health_poll_interval_secs=1
'''
            (folder / "state/credentials").mkdir(parents=True)
        else:
            token = secrets.token_hex(32)
            (root / "c/state/credentials" / ids[n]).write_text(token)
            (folder / "verifier").write_text(hashlib.sha256(token.encode()).hexdigest())
            config += f'''storage_root="{base}/store"
expected_node_id="{ids[n]}"
node_name="{n}"
credential_verifier_file="{base}/verifier"
'''
        (folder / "config.toml").write_text(config)
    if docker:
        shutil.copy("deploy/compose.yaml", root)
        (root / ".env").write_text(f"OWNER={os.getuid()}:{os.getgid()}\nPORT={ports['c']}\n")
        for role in ("node", "coordinator"):
            context = root / role
            image = context / "root"
            image.mkdir(parents=True)
            shutil.copy("deploy/Dockerfile", context)
            binary = "target/debug/meshdrive-" + role
            sp.run(["strip", "-o", image / "daemon", binary], check=True)
            for word in sp.check_output(["ldd", binary], text=True).split():
                if word.startswith("/"):
                    destination = image / word.lstrip("/")
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy(word, destination)
            for item in image.rglob("*"):
                item.chmod(0o755)
        compose("config", "-q")
        compose("up", "--build", "-d")

def start(names):
    if docker:
        compose("start", *["coordinator" if n == "c" else n for n in names])
    else:
        for n in names:
            role = "coordinator" if n == "c" else "node"
            processes[n] = sp.Popen(["target/debug/meshdrive-" + role, root/n/"config.toml"])

def stop(names):
    if docker:
        compose("stop", *["coordinator" if n == "c" else n for n in names])
    else:
        for n in names:
            p = processes.pop(n, None)
            if p:
                p.terminate()
                try:
                    p.wait(timeout=15)
                except sp.TimeoutExpired:
                    p.kill()
                    p.wait()

client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
def call(path, data=None, filename="demo.bin"):
    headers = {"Authorization": "Bearer " + admin}
    if isinstance(data, dict):
        headers["Content-Type"] = "application/json"
        data = json.dumps(data).encode()
    elif data:
        headers["x-file-name"] = filename
    url = f"http://127.0.0.1:{ports['c']}/api/v1/" + path
    with client.open(urllib.request.Request(url, data, headers), timeout=10) as response:
        return response.read() if path.endswith("/download") else json.load(response)

def wait(check):
    for _ in range(100):
        try:
            if check():
                return
        except OSError as error:
            if _ == 99:
                raise error
        time.sleep(.2)
    raise RuntimeError("cluster did not converge")

def run():
    if not docker:
        start(services)
    for n, identity in ids.items():
        endpoint = f"http://{n}:9000" if docker else f"http://127.0.0.1:{ports[n]}"
        state = Path("/data") if docker else root/"c"
        wait(lambda: call("nodes", dict(expected_node_id=identity, display_name=n, failure_domain="same-host",
             endpoint_url=endpoint, outbound_credential_ref=str(state/"state/credentials"/identity))))
    healthy = lambda: call("cluster")["eligible_nodes"] == 3
    wait(healthy)
    if args.cluster:
        print(f"Healthy cluster at http://127.0.0.1:{ports['c']} in {root}")
        return
    source = os.urandom(9 * 1024 * 1024)
    path = "files/" + call("files", source)["file_id"] + "/download"
    with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro", uri=True) as db:
        rows = db.execute("SELECT node_id,generation_id FROM chunk_replicas WHERE placement_state='CONFIRMED'").fetchall()
    db.close()
    print("placements", rows)
    assert len(rows) == 3 * rf and {owner for owner, _ in rows} == set(ids.values())
    copies = {}
    for owner, gen in rows:
        node = next(n for n in ids if ids[n] == owner)
        physical, = (root/node/"store").rglob(gen+".devchunk")
        copies.setdefault(gen, {})[owner] = physical.read_bytes()
    assert len(copies) == 3
    assert all(len(c) == rf and len(set(c.values())) == 1 for c in copies.values())
    assert call("cluster")["effective_replication_factor"] == rf
    call("files", source, "same.bin")
    def check_copies():
        assert sum(len(list((root/n/"store").rglob("*.devchunk"))) for n in ids) == len(rows)
        with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro", uri=True) as db:
            assert set(db.execute("SELECT node_id,generation_id FROM chunk_replicas")) == set(rows)
        db.close()
    check_copies()
    assert not (root/"c/unused").exists()
    assert call(path) == source
    print("verified SHA256", hashlib.sha256(source).hexdigest())
    stop(services)
    start(services)
    wait(healthy)
    assert call(path) == source
    call("files", source, "duplicate.bin")
    check_copies()
    print("restart verified")
    stop([node])
    wait(lambda: call("cluster")["eligible_nodes"] == 2)
    if rf == 2:
        assert call(path) == source
        verify = path.replace("/download", "/verify")
        report = call(verify, {})["replicas"]
        assert report["confirmed"] == 6 and report["below_requirement"] > 0
        degraded = call("cluster")["replication"]
        print("degraded", degraded)
        assert degraded["insufficient_recent_verification"] > 0 and degraded["under_replicated"] == 0
        try:
            call("files?replication_factor=3", os.urandom(1024), "reject.bin")
        except urllib.error.HTTPError as error:
            assert error.code == 507, error.code
            print("unique RF3 rejected", error.code)
        else:
            raise RuntimeError("accepted insufficient replication")
    else:
        try:
            call("files", source, "offline-duplicate.bin")
        except urllib.error.HTTPError as error:
            assert error.code == 503, error.code
            print("offline dedup rejected", error.code)
        else:
            raise RuntimeError("reused an unavailable generation")
        try:
            result = call(path)
        except (http.client.IncompleteRead, http.client.RemoteDisconnected, urllib.error.HTTPError) as error:
            if isinstance(error, urllib.error.HTTPError):
                assert error.code in (422, 503)
            print("outage", type(error).__name__)
        else:
            raise RuntimeError(f"unexpected successful response of {len(result)} bytes")
    start([node])
    wait(healthy)
    assert call(path) == source
    if rf == 2:
        assert call(verify, {})["replicas"]["verified"] == 6
        assert call("cluster")["replication"]["insufficient_recent_verification"] == 0
    check_copies()
    print("recovery verified")

if args.cluster:
    root = args.cluster.absolute()
    root.mkdir()
    prepare()
    run()
    raise SystemExit

with tempfile.TemporaryDirectory(prefix="meshdrive-") as tmp:
    root = Path(tmp)
    try:
        prepare()
        run()
    finally:
        if docker and (root/"compose.yaml").exists():
            compose("down", "--rmi", "local")
        elif not docker:
            stop(services)
