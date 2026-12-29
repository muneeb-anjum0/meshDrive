"""Run from workspace root after cargo build --workspace --locked."""
import argparse, ssl, struct, concurrent.futures
import hashlib, http.client, json, os, secrets, shutil, socket, sqlite3
import subprocess as sp
import tempfile, time, urllib.request, urllib.error, uuid
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--docker", action="store_true")
parser.add_argument("--cluster", type=Path, help="provision Compose in a new directory and leave it running")
parser.add_argument("--rf1", action="store_true", help="exercise historical single-copy mode")
parser.add_argument("--legacy", action="store_true", help="INSECURE plaintext compatibility test")
parser.add_argument("--recovery",action="store_true",help="exercise secure recovery policy")
parser.add_argument("--cli", action="store_true", help="exercise the secure CLI and recovery")
parser.add_argument("--web", type=Path, help="copy a trusted Vite build into a secure --cluster lab")
parser.add_argument("--empty-web", action="store_true", help="leave all provisioned web lab nodes awaiting administrator approval")
parser.add_argument("--defer-node3", action="store_true", help="leave the last secure web lab node provisioned for browser enrollment")
parser.add_argument("--lan", action="store_true", help="exercise seven private IP endpoints on an isolated Compose bridge")
args = parser.parse_args()
if args.lan:
    if any((args.cluster, args.legacy, args.cli, args.rf1, args.recovery)):
        parser.error("--lan requires a standalone secure demonstration")
    args.docker = True
    subnet = f"10.{secrets.randbelow(254)+1}.{secrets.randbelow(254)}"

if args.empty_web and (not args.web or args.defer_node3):
    parser.error("--empty-web requires --web without --defer-node3")
if args.defer_node3 and not args.web:
    parser.error("--defer-node3 requires --web")
if args.web and (not args.cluster or args.legacy or args.rf1):
    parser.error("--web requires a secure --cluster")
if args.cli:
    args.recovery = True
if args.recovery and (args.legacy or args.rf1 or args.cluster):
    parser.error("--recovery requires an isolated secure cluster")
secure = not (args.legacy or args.rf1)
scheme = "https" if secure else "http"
rf = 1 if args.rf1 else 2
docker = args.docker or bool(args.cluster)
if not __debug__:
    parser.error("smoke checks require assertions")
os.umask(0o077)
services = ["c"] + [f"node{i}" for i in range(1, 8 if args.lan else 4)]
def lan_ip(name):
    return f"{subnet}.{10 + services.index(name)}"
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

# Temporary directory suffixes can contain invalid image separators.
# Pin every command to this lab to isolate cleanup from ambient projects.
project = "meshdrive-" + uuid.uuid4().hex
compose_cmd = ["docker", "compose", "--project-name", project]

def compose(*args):
    sp.run([*compose_cmd, *args], cwd=root, check=True, timeout=150)

def host(n):
    return f"127.0.0.{services.index(n)+1}" if secure else "127.0.0.1"

def openssl(*args):
    sp.run(["openssl", *args], cwd=root, check=True, timeout=20, stdout=sp.DEVNULL, stderr=sp.DEVNULL)

def issue(n, san, days=7, purpose="serverAuth", authority="ca"):
    openssl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-noenc",
            "-keyout", n+"/server.key", "-out", "request.csr", "-subj", "/CN="+n)
    (root/"extensions").write_text(f"subjectAltName={san}\nextendedKeyUsage={purpose}\nbasicConstraints=critical,CA:FALSE\nauthorityKeyIdentifier=keyid:always\nsubjectKeyIdentifier=hash\nkeyUsage=critical,digitalSignature\n")
    openssl("x509", "-req", "-in", "request.csr", "-CA", authority+".pem", "-CAkey", authority+".key",
            "-set_serial", str(secrets.randbits(128)), "-days", str(days), "-extfile", "extensions", "-out", n+"/server.pem")

def ca(name):
    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-noenc",
            "-days", "10", "-subj", "/CN=MeshDrive-"+name, "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-addext", "subjectKeyIdentifier=hash",
            "-keyout", name+".key", "-out", name+".pem")

def prepare():
    global client
    if secure:
        ca("ca")
        tls = ssl.create_default_context(cafile=str(root/"ca.pem"))
        tls.minimum_version = ssl.TLSVersion.TLSv1_3
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=tls))
    for n in services:
        folder = root / n
        folder.mkdir()
        base = Path("/data") if docker else folder
        bind = "0.0.0.0:9000" if docker else f"{host(n)}:{ports[n]}"
        config = f'''state_dir="{base}/state"
bind_addr="{bind}"
development_mode={str(not secure).lower()}
allow_docker_network_bind={str(docker).lower()}
'''
        if args.lan and n != "c":
            config = f'state_dir="/data/state"\nbind_addr="{lan_ip(n)}:9000"\nprivate_lan=true\nquota_bytes=314572800\n'
        if n == "c":
            config += f'''payload_dir="{base}/unused"
storage_mode="remote_cluster"
default_replication_factor={rf}
allow_docker_node_endpoints={str(docker).lower()}
health_poll_interval_secs=1
'''
            if args.lan:
                config = config.replace("allow_docker_node_endpoints=true","allow_docker_node_endpoints=false")
                config += "lan_node_endpoints=" + json.dumps([lan_ip(node)+":9000" for node in ids]) + "\n"
            if args.recovery:
                config+="chunk_size_bytes=131072\nrecovery={interval=1,scrub_interval=2,outage_grace=3,retry=1,retry_max=4,workers=2}\n"
            (folder / "state/credentials").mkdir(parents=True)
            (folder / "state/admin.token").write_text(admin)
            if secure:
                sp.run(["target/debug/meshdrive-coordinator", "init-key", folder/"master.key"], check=True)
                shutil.copy(root/"ca.pem", folder/"ca.pem")
                config += f'master_key_file="{base}/master.key"\nnode_ca_file="{base}/ca.pem"\n'
        else:
            token = secrets.token_hex(32)
            (root / "c/state/credentials" / ids[n]).write_text(token)
            (folder / "verifier").write_text(hashlib.sha256(token.encode()).hexdigest())
            config += f'''storage_root="{base}/store"
expected_node_id="{ids[n]}"
node_name="{n}"
credential_verifier_file="{base}/verifier"
'''
        if secure:
            issue(n, "IP:"+lan_ip(n) if args.lan and n!="c" else "DNS:"+n if docker and n!="c" else "IP:"+host(n))
            config += f'[tls]\ncertificate="{base}/server.pem"\nprivate_key="{base}/server.key"\n'
        if n == "c" and args.web:
            shutil.copytree(args.web, folder / "web")
            config += f'[web]\nroot="/data/web"\norigin="https://127.0.0.1:{ports["c"]}"\n'
        (folder / "config.toml").write_text(config)
    if docker:
        if args.lan:
            # Keep the standard container hardening and ingress, but assign
            # stable IPs to each private storage interface for IP SAN checks.
            template = Path("deploy/compose.yaml").read_text()
            header, tail = template.split("  node1:", 1)
            networks = tail[tail.index("\nnetworks:"):]
            nodes = "".join(f'  {n}:\n    <<: *service\n    networks:\n      default:\n        ipv4_address: {lan_ip(n)}\n    volumes: ["./{n}:/data:Z"]\n' for n in ids)
            networks = networks.replace("internal: true", f"internal: true\n    ipam:\n      config:\n        - subnet: {subnet}.0/24")
            (root/"compose.yaml").write_text(header+nodes+networks)
        else:
            shutil.copy("deploy/compose.yaml", root)
        (root / ".env").write_text(f"COMPOSE_PROJECT_NAME={project}\nOWNER={os.getuid()}:{os.getgid()}\nPORT={ports['c']}\n")
        for role in ("node", "coordinator"):
            context = root / role
            image = context / "root"
            image.mkdir(parents=True)
            shutil.copy("deploy/Dockerfile", context)
            shutil.copy("deploy/.dockerignore", context)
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
def call(path, data=None, filename="demo.bin", method=None):
    headers = {"Authorization": "Bearer " + admin}
    if isinstance(data, dict):
        headers["Content-Type"] = "application/json"
        data = json.dumps(data).encode()
    elif data is not None:
        headers["x-file-name"] = filename
    url = f"{scheme}://127.0.0.1:{ports['c']}/api/v1/" + path
    with client.open(urllib.request.Request(url, data, headers, method=method), timeout=90) as response:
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

def recovery(path, source, copies, node):
    def query(sql, params=()):
        with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro",uri=True) as db:
            rows = db.execute(sql,params).fetchall()
        db.close()
        return rows

    def protection(g):
        return call("generations/"+g+"/protection")

    def physical(n,g):
        return next((root/n/"store").rglob(g+".mchk"))

    def confirmed(g,n):
        return query("SELECT observation FROM durable_replicas WHERE generation_id=? AND node_id=?", (g,ids[n])) == [('VALID',)]

    def service(owner):
        return next(n for n in ids if ids[n]==owner)

    def reject_retire(n):
        try:
            call("nodes/"+ids[n]+"/retire",{})
        except urllib.error.HTTPError as e:
            assert e.code==409
        else:
            raise AssertionError("unsafe retirement")

    def restart_quota(n, config):
        stop([n])
        (root/n/"config.toml").write_text(config)
        start([n])

    for route in ["repairs","orphans","nodes/"+ids[node]+"/drain"]:
        try:
            client.open(f"{scheme}://127.0.0.1:{ports['c']}/api/v1/"+route,timeout=5)
        except urllib.error.HTTPError as error:
            assert error.code==401
        else:
            raise AssertionError("unprotected maintenance route")
    assert len(copies)==3 and all(len(x)==2 and len(set(x.values()))==1 for x in copies.values())
    affected = [g for g in copies if ids[node] in copies[g]]
    stop([node])
    wait(lambda: call("cluster")["eligible_nodes"]==2)
    assert call(path)==source
    wait(lambda: all(protection(g)["verified"]>=2 for g in affected))
    wait(lambda: all(any(j["generation_id"]==g and j["state"]=="COMPLETED" for j in call("repairs")) for g in affected))
    for g in affected:
        dest=next(n for n in ids if ids[n] not in copies[g])
        assert confirmed(g,dest) and physical(dest,g).read_bytes()==copies[g][ids[node]]
    print("outage retrieval and canonical replacements",len(affected),flush=True)
    start([node])
    wait(lambda: all(protection(g)["verified"]==3 for g in affected))
    assert call("cluster")["recovery"]["excess"]>=len(affected)
    print("returning copies reauthenticated",flush=True)

    # A separate generation has an unused destination. Temporarily constrain
    # that node's actual quota to its existing managed bytes.
    small=os.urandom(35000)
    fid=call("files",small,"repair.bin")["file_id"]
    g,=query("SELECT generation_id FROM file_chunks WHERE file_id=?",(fid,))[0]
    owners=[service(n) for n, in query("SELECT node_id FROM durable_replicas WHERE generation_id=?",(g,))]
    spare=next(n for n in ids if n not in owners)
    config=(root/spare/"config.toml").read_text()
    used=sum(p.stat().st_size for p in (root/spare/"store").rglob("*.mchk"))
    restart_quota(spare,f"quota_bytes={used}\n"+config)
    wait(lambda: call("nodes/"+ids[spare])["allocatable_bytes"]==0)
    missing=next(gen for gen in copies if gen not in affected)
    victim=next(n for n in owners if ids[n] in copies[missing])
    bad=physical(victim,g)
    canonical=bad.read_bytes()
    bad.write_bytes(canonical[:-1]+bytes([canonical[-1]^1]))
    wait(lambda: any(j["generation_id"]==g and j["last_error"]=="CAPACITY" for j in call("repairs?state=BLOCKED")))
    assert protection(g)["bad"]==1 and call("files/"+fid+"/download")==small
    print("scrubber detected corruption, replacement blocked on quota",flush=True)
    restart_quota(spare,config)
    wait(lambda: confirmed(g,spare))
    assert physical(spare,g).read_bytes()==canonical and bad.read_bytes()!=canonical
    assert call("files/"+fid+"/download")==small
    print("capacity restored and corrupt replica bypassed",flush=True)

    # Remove one object from the visible namespace without destroying it.
    hidden=physical(victim,missing)
    saved=hidden.read_bytes()
    hidden.rename(hidden.with_suffix(".fixture"))
    wait(lambda: confirmed(missing,node))
    assert physical(node,missing).read_bytes()==saved
    print("missing replica replaced",flush=True)

    # Force a live dependency on victim and exercise reversible draining.
    other="nodes/"+ids[spare]+"/drain"
    assert call(other,{})["intent"]=="DRAINING"
    reject_retire(spare)
    extra=call("files",small+b"more","drain.bin")["file_id"]
    new,=query("SELECT generation_id FROM file_chunks WHERE file_id=?",(extra,))[0]
    assert confirmed(new,victim) and not confirmed(new,spare)
    assert call(other,method="DELETE")["intent"]=="ACTIVE"
    assert len(call("orphans?limit=1"))==1 and len(call("repairs?limit=1"))==1
    assert call("generations/"+new+"/protection",{})["rf"]==2
    endpoint="nodes/"+ids[victim]
    reject_retire(victim)
    assert not call(endpoint+"/drain",{})["safe_to_retire"]
    assert call(path)==source
    if docker:
        stop(["c"])
    else:
        coordinator=processes.pop("c")
        coordinator.kill()
        coordinator.wait(timeout=10)
    start(["c"])
    wait(lambda: call(endpoint+"/drain")["intent"]=="DRAINING")
    wait(lambda: call(endpoint+"/drain")["safe_to_retire"])
    assert confirmed(new,spare) and physical(spare,new).read_bytes()==physical(victim,new).read_bytes()
    assert call(endpoint+"/retire",{})["intent"]=="RETIRED"
    assert call(path)==source and call("files/"+extra+"/download")==small+b"more"
    assert call("cluster")["recovery"]["completed"]>=len(affected)+1
    print("drain, restart, retirement and exact retrieval verified",len(source),hashlib.sha256(source).hexdigest(),flush=True)

def cli(*args, code=0):
    result = sp.run([*command, "--json", *args], capture_output=True, timeout=120,
                    stdin=sp.DEVNULL)
    assert admin.encode() not in result.stdout + result.stderr
    assert result.returncode == code, (args, result.returncode, result.stderr)
    if code:
        assert not result.stdout
        return json.loads(result.stderr)
    assert not result.stderr
    return json.loads(result.stdout)


def exercise_cli():
    from cli_roundtrip import roundtrip
    assert cli("doctor")["authenticated"]
    assert cli("status")["cluster"]["eligible_nodes"] == 3
    assert len(cli("nodes", "list")["nodes"]) == 3
    assert not cli("ls")["files"]
    source = root / "café & + #.bin"
    data = os.urandom(300000)
    source.write_bytes(data)
    fid = roundtrip(command, source, root/"initial")
    print("CLI RF2", fid, len(data), hashlib.sha256(data).hexdigest(), flush=True)
    assert cli("ls", "--limit", "1")["files"][0]["file_id"] == fid
    assert cli("search", "é & + #")["files"][0]["name"] == source.name
    entries = cli("inspect", fid, "--manifest")["manifest_entries"]
    assert len(entries) == 3
    cli("rename", fid, "renamed λ")
    assert cli("inspect", fid)["file"]["name"] == "renamed λ"
    duplicate = cli("upload", source)["file_id"]
    assert cli("inspect", duplicate, "--manifest")["manifest_entries"] == entries
    assert cli("status")["cluster"]["replication"]["generations"] == 3
    failed = cli("upload", source, "--name", "rf5", "--replicas", "5", code=1)
    assert failed["error"] == "insufficient_capacity", failed
    cli("upload", source, "--replicas", "6", code=2)
    cli("upload", root/"absent", code=6)
    cli("upload", root, "--name", "directory", code=6)
    cli("rm", fid, code=2)
    cli("download", str(uuid.uuid4()), code=1)
    generation = entries[0]["generation_id"]
    cli("repairs", "evaluate", generation)
    owners = [row["node_id"] for row in cli("repairs", "orphans")
              if row["generation_id"] == generation]
    assert len(owners) == 2
    victim = next(n for n in ids if ids[n] in owners)
    spare = next(n for n in ids if ids[n] not in owners)
    node = ids[victim]
    assert cli("nodes", "inspect", node)["node_id"] == node
    cli("nodes", "retire", node, code=2)
    cli("nodes", "retire", node, "--yes", code=1)
    stop([victim])
    wait(lambda: call("cluster")["eligible_nodes"] == 2)
    cli("download", fid, "--output", root/"outage")
    assert (root/"outage").read_bytes() == data
    def replacements():
        return [j for j in cli("repairs", "list", "--state", "COMPLETED")
                if j["generation_id"] == generation]
    wait(replacements)
    detail = cli("repairs", "inspect", str(replacements()[0]["job_id"]))
    assert detail["destination"] == ids[spare] and detail["source"] in owners, detail
    assert cli("repairs", "protection", generation)["verified"] >= 2
    print("CLI verified outage retrieval and automatic replacement", flush=True)
    start([victim])
    wait(lambda: call("cluster")["eligible_nodes"] == 3)
    stop(["c"])
    start(["c"])
    wait(lambda: call("cluster")["eligible_nodes"] == 3)
    cli("download", fid, "--output", root/"restart")
    assert (root/"restart").read_bytes() == data
    uploads = cli("transfers", "list")["transfers"]
    assert all(t["target_file_name"] in [source.name, "rf5"] for t in uploads)
    assert cli("transfers", "inspect", uploads[0]["upload_id"]) == uploads[0]
    cli("nodes", "drain", node)
    assert cli("nodes", "cancel-drain", node)["intent"] == "ACTIVE"
    # Constrain the spare for a fresh generation, observe a blocked drain.
    small = root/"small"
    small.write_bytes(os.urandom(8192))
    extra = cli("upload", small)["file_id"]
    g = cli("inspect", extra, "--manifest")["manifest_entries"][0]["generation_id"]
    owners = [r["node_id"] for r in cli("repairs", "orphans") if r["generation_id"] == g]
    node = owners[0]
    spare = next(n for n in ids if ids[n] not in owners)
    conf = root/spare/"config.toml"
    original = conf.read_text()
    stop([spare])
    used = sum(p.stat().st_size for p in (root/spare/"store").rglob("*.mchk"))
    conf.write_text(f"quota_bytes={used}\n"+original)
    start([spare])
    wait(lambda: call("nodes/"+ids[spare])["allocatable_bytes"] == 0)
    assert cli("nodes", "drain", node)["remaining"] > 0
    status = lambda: cli("nodes", "drain-status", node)
    wait(lambda: status()["capacity_blocked"] > 0)
    assert not status()["safe_to_retire"]
    cli("nodes", "retire", node, "--yes", code=1)
    stop([spare])
    conf.write_text(original)
    start([spare])
    wait(lambda: status()["safe_to_retire"])
    assert cli("nodes", "retire", node, "--yes")["intent"] == "RETIRED"
    assert cli("rm", fid, "--yes")["physical_gc"] is False
    assert cli("inspect", fid)["file"]["state"] == "DELETED"
    cli("download", fid, "--output", root/"deleted", code=1)
    cli("download", duplicate, "--output", root/"shared")
    assert (root/"shared").read_bytes() == data
    for n in [0, 4*1024*1024+1]:
        source = root/f"payload-{n}"
        source.write_bytes(os.urandom(n))
        roundtrip(command, source, root/f"size-{n}")
    cli("logout")
    cli("status", code=3)
    print("CLI verified restart, capacity blocking, safe retirement, shared bytes, empty and large transfers", flush=True)


def exercise_lan():
    mib = 1024**2
    def pool():
        return call("cluster")["pool"]

    snapshot = pool()
    assert call("cluster")["total_nodes"] == 7
    assert snapshot["configured_bytes"] == snapshot["eligible_bytes"] == 2100*mib
    assert snapshot["allocatable_bytes"] == 2100*mib and snapshot["eligible_domains"] == 2
    print("7 logical nodes, 2100 MiB raw, RF2 upper bound 1050 MiB", flush=True)
    data = os.urandom(256*1024)
    fid = call("files", data)["file_id"]
    path = f"files/{fid}/download"
    assert call(path) == data
    with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro", uri=True) as db:
        rows = db.execute("SELECT node_id,generation_id,failure_domain FROM durable_replicas JOIN storage_nodes USING(node_id)").fetchall()
    db.close()
    assert len(rows) == 2 and len({r[2] for r in rows}) == 2
    owners = []
    for identity, generation, domain in rows:
        name = next(n for n in ids if ids[n] == identity)
        owners.append(name)
        payload, = (root/name/"store").rglob(generation+".mchk")
        assert payload.stat().st_size > len(data) and data not in payload.read_bytes()
        print("Confirmed encrypted owner", name, domain)
    wait(lambda: pool()["observed_payload_bytes"] > len(data)*2)
    assert pool()["logical_bytes"] == len(data) and pool()["allocatable_bytes"] < 2100*mib
    stop(owners[:1])
    wait(lambda: call("cluster")["eligible_nodes"] == 6)
    assert pool()["reachable_bytes"] == pool()["eligible_bytes"] == 1800*mib
    assert call(path) == data
    print("During outage", call("generations/"+rows[0][1]+"/protection")["health"])
    start(owners[:1])
    wait(lambda: call("cluster")["eligible_nodes"] == 7)
    assert call("nodes/"+ids[owners[0]])["capacity_fresh"] and call(path) == data
    # Change quotas on restart, including a reduction below existing usage.
    stop(list(ids))
    quotas = dict(zip(ids, (100,200,300,500,300,300,300)))
    quotas[owners[0]] = 0
    for name, amount in quotas.items():
        config = root/name/"config.toml"
        config.write_text(config.read_text().replace("quota_bytes=314572800",f"quota_bytes={max(1,amount*mib)}"))
    start(list(ids))
    total = sum(quotas.values())*mib + 1
    wait(lambda: pool()["reachable_bytes"] == total and call("cluster")["eligible_nodes"] == 6)
    assert pool()["eligible_bytes"] == total-1
    assert call("nodes/"+ids[owners[0]])["allocatable_bytes"] == 0 and call(path) == data
    print("Heterogeneous quotas, restart, identity, exhausted node and retained reads verified", flush=True)
    # Exercise the free-space floor without filling the host filesystem.
    spare = next(name for name in ids if name not in owners)
    stop([spare])
    config = root/spare/"config.toml"
    config.write_text("filesystem_safety_reserve_bytes=9223372036854775807\n" + config.read_text())
    start([spare])
    wait(lambda: pool()["reachable_bytes"] == total and call("nodes/"+ids[spare])["allocatable_bytes"] == 0)
    assert pool()["eligible_bytes"] == total - 1 - quotas[spare]*mib
    # Require evidence of a replacement, not just acceptance of the drain request.
    call("nodes/"+ids[owners[0]]+"/drain", {})
    wait(lambda: any(j["state"] == "COMPLETED" and j["generation_id"] == generation for j in call("repairs")))
    wait(lambda: call(f"generations/{generation}/protection")["verified"] >= 2)
    with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro", uri=True) as db:
        valid = {row[0] for row in db.execute(
            "SELECT node_id FROM durable_replicas WHERE generation_id=? AND observation='VALID'", (generation,))}
    db.close()
    assert valid - {ids[name] for name in owners} and ids[spare] not in valid
    assert call(path) == data
    print("Filesystem floor and completed repair to another private endpoint verified", flush=True)


def run():
    global command
    if args.cli:
        command = ["target/debug/meshdrive", "--config", root/"client/config.toml"]
    if not docker:
        start(services)
    if args.cli:
        wait(lambda: call("cluster"))
        cli("init", "--endpoint", f"https://127.0.0.1:{ports['c']}", "--ca-cert", root/"ca.pem")
        cli("login", "--token-file", root/"c/state/admin.token")
    for n, identity in ids.items():
        if args.empty_web or (args.defer_node3 and n == "node3"):
            continue
        endpoint = f"{scheme}://{n}:9000" if docker else f"{scheme}://{host(n)}:{ports[n]}"
        if args.lan:
            endpoint = f"https://{lan_ip(n)}:9000"
        state = Path("/data") if docker else root/"c"
        if args.cli:
            register = ["nodes", "register", identity, "--name", n, "--url", endpoint,
                        "--credential-ref", state/"state/credentials"/identity]
            assert cli(*register)["node_id"] == identity
            cli(*register, code=1)
            continue
        wait(lambda: call("nodes", dict(expected_node_id=identity, display_name=n, failure_domain=("group-a" if n in ("node1","node2") else "group-b") if args.lan else "same-host",
             endpoint_url=endpoint, outbound_credential_ref=str(state/"state/credentials"/identity))))
    healthy = lambda: call("cluster")["eligible_nodes"] == (0 if args.empty_web else 2 if args.defer_node3 else len(ids))
    wait(healthy)
    if secure:
        assert all((root/n/"server.key").stat().st_mode & 0o077 == 0 for n in services)
        assert not any((root/n/"master.key").exists() for n in ids)
        if docker:
            containers = sp.check_output([*compose_cmd,"ps","-q"],cwd=root,text=True).split()
            assert len(containers) == len(services)
            for item in json.loads(sp.check_output(["docker","inspect",*containers])):
                name = item["Config"]["Labels"]["com.docker.compose.service"]
                folder = "c" if name=="coordinator" else name
                assert item["Config"]["User"] == f"{os.getuid()}:{os.getgid()}"
                assert not item["HostConfig"]["Privileged"] and item["HostConfig"]["ReadonlyRootfs"]
                assert all(v.startswith(("PATH=", "LD_LIBRARY_PATH=")) for v in item["Config"]["Env"])
                assert all(Path(m["Source"]).is_relative_to(root/folder) for m in item["Mounts"])
                if name!="coordinator":
                    assert not item["HostConfig"]["PortBindings"]
                    assert len(item["NetworkSettings"]["Networks"])==1
            print("checked service mounts, users, environment and port bindings")
        # Send no credentials over the deliberately incorrect connection.
        try:
            h = http.client.HTTPConnection("127.0.0.1", ports["c"], timeout=5)
            h.request("GET","/ready")
            h.getresponse()
        except (OSError,http.client.HTTPException):
            print("plaintext connection refused")
        else:
            raise AssertionError("TLS endpoint accepted HTTP")
        finally:
            h.close()
    if args.lan:
        return exercise_lan()
    if args.cli:
        return exercise_cli()
    if args.cluster:
        print(f"Healthy cluster at {scheme}://127.0.0.1:{ports['c']} in {root}")
        return
    source = os.urandom(300000 if args.recovery else 9 * 1024 * 1024)
    path = "files/" + call("files", source)["file_id"] + "/download"
    with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro", uri=True) as db:
        rows = db.execute("SELECT node_id,generation_id FROM chunk_replicas WHERE placement_state='CONFIRMED'").fetchall()
    db.close()
    print("placements", rows)
    assert len(rows) == 3 * rf and {owner for owner, _ in rows} == set(ids.values())
    copies = {}
    for owner, gen in rows:
        node = next(n for n in ids if ids[n] == owner)
        physical, = (root/node/"store").rglob(gen+(".mchk" if secure else ".devchunk"))
        copies.setdefault(gen, {})[owner] = physical.read_bytes()
        if secure:
            raw = copies[gen][owner]
            magic, version, algorithm, nonce, length = struct.unpack("<4sHH24sI", raw[:36])
            assert (magic,version,algorithm)==(b"MDCH",1,1)
            assert len(raw)==length+52 and source[:64] not in raw
    if secure:
        with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro",uri=True) as db:
            assert db.execute("SELECT sum(bytes) FROM capacity_reservations").fetchone()[0] == 2*(len(source)+3*52)
            assert db.execute("SELECT count(*) FROM chunk_generations WHERE payload_format='mdch_xchacha20poly1305_v1'").fetchone()[0]==3
        db.close()
    if args.recovery:
        return recovery(path,source,copies,node)
    assert len(copies) == 3
    assert all(len(c) == rf and len(set(c.values())) == 1 for c in copies.values())
    assert call("cluster")["effective_replication_factor"] == rf
    call("files", source, "same.bin")
    def check_copies():
        assert sum(len(list((root/n/"store").rglob("*.mchk" if secure else "*.devchunk"))) for n in ids) == len(rows)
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
    if secure:
        target, = (root/node/"store").rglob(gen+".mchk")
        original = target.read_bytes()
        try:
            target.write_bytes(original[:-1]+bytes([original[-1]^1]))
            assert call(path)==source
            assert call(verify,{})["replicas"]["corrupt"]==1
            print("corrupted copy rejected, reconstruction verified")
        finally:
            target.write_bytes(original)
        empty = call("files", b"", "empty")
        assert call("files/"+empty["file_id"]+"/download")==b""
        sample=os.urandom(65536)
        with concurrent.futures.ThreadPoolExecutor(2) as executor:
            results=list(executor.map(lambda i: call("files", sample, f"same-{i}"), range(2)))
        assert all(call("files/"+r["file_id"]+"/download")==sample for r in results)
        call("files?replication_factor=3",sample,"extend")
        with sqlite3.connect(f"file:{root}/c/state/metadata.db?mode=ro",uri=True) as db:
            extra=db.execute("SELECT generation_id FROM chunk_generations WHERE payload_length=?",(len(sample)+52,)).fetchall()
        db.close()
        assert len(extra)==1
        replicas=[next((root/n/"store").rglob(extra[0][0]+".mchk")).read_bytes() for n in ids]
        assert len(set(replicas))==1
        print("concurrent dedup and canonical RF3 extension verified")
        if not docker:
            stop(["c"])
            key=root/"c/master.key"
            backup=root/"backup.key"
            key.rename(backup)
            def reject():
                proc=sp.run(["target/debug/meshdrive-coordinator",root/"c/config.toml"],capture_output=True,timeout=10)
                assert proc.returncode==1
            reject()
            sp.run(["target/debug/meshdrive-coordinator","init-key",key],check=True)
            reject()
            shutil.copyfile(backup,key)
            start(["c"])
            wait(healthy)
            assert call(path)==source
            print("missing and wrong keys rejected, backup restored")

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
        with sqlite3.connect(
            f"file:{root}/c/state/metadata.db?mode=ro",
            uri=True,
        ) as db:
            integrity = db.execute("PRAGMA integrity_check").fetchall()
            violations = db.execute("PRAGMA foreign_key_check").fetchall()
            assert integrity == [("ok",)], integrity
            assert not violations, violations
        db.close()
        print("SQLite integrity and foreign-key checks passed")
    finally:
        if docker and (root/"compose.yaml").exists():
            compose("down", "--rmi", "local")
        elif not docker:
            stop(services)
