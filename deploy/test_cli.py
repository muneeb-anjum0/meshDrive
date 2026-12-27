"""Adversarial transport and publication checks against the real CLI."""
import http.server
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import ssl
import subprocess as sp
import tempfile
import threading
import time
import unittest
import uuid

BINARY = Path("target/debug/meshdrive").absolute()
FILE = str(uuid.uuid4())
DIGEST = "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
TOKEN = secrets.token_hex(32)
METADATA = dict(file_id=FILE, name="example", size_bytes=3, file_plaintext_digest=DIGEST,
                chunk_size_bytes=131072, chunk_count=1, effective_replication_factor=2,
                state="COMMITTED", created_at="2026-01-01T00:00:00Z",
                updated_at="2026-01-01T00:00:00Z", deleted_at=None)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, value, status=200):
        data = value if isinstance(value, bytes) else json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        mode = self.server.mode
        self.server.paths.append(self.path)
        auth = self.headers.get("Authorization")
        if self.path in ["/health", "/ready"]:
            if auth:
                self.server.leaked = True
            if self.path == "/health":
                return self.send(dict(status="ok", protocol_version=2 if mode == "old" else 1))
            return self.send(dict(ready=True, development_mode=False,
                                  effective_replication_factor=2,
                                  payload_format="mdch_xchacha20poly1305_v1"))
        if auth != "Bearer " + TOKEN or mode == "unauthorized":
            return self.send({}, 401)
        if mode == "redirect":
            self.send_response(307)
            self.send_header("Location", "/trap")
            self.end_headers()
            return
        if mode == "forbidden":
            return self.send({}, 403)
        if mode == "unexpected":
            return self.send({}, 202)
        if mode == "malformed":
            return self.send(b"{")
        if mode in ("big", "big_error"):
            self.send_response(500 if mode == "big_error" else 200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(16385 if mode == "big_error" else 5000000))
            self.end_headers()
            return
        if mode == "slow":
            time.sleep(2)
            return
        if self.path.endswith("/cluster"):
            return self.send(dict(storage_mode="remote_cluster", total_nodes=3, eligible_nodes=3,
                                  unavailable_nodes=0, effective_replication_factor=2))
        if self.path.endswith("/download"):
            body = dict(corrupt=b"abd", trailing=b"abcd", truncated=b"a").get(mode, b"abc")
            self.send_response(200)
            self.send_header("Content-Length", str(max(len(body), 3)))
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("x-meshdrive-file-digest", DIGEST)
            self.end_headers()
            if mode in ["pause", "race", "stall"]:
                self.wfile.write(body[:1])
                self.server.started.set()
                self.server.resume.wait(5)
                body = body[1:]
            try:
                self.wfile.write(body)
            except OSError:
                pass
            return
        name = dict(unsafe="../escape", control="bad\x1b[2J", echo=TOKEN).get(mode, "example")
        return self.send(dict(file=dict(METADATA, name=name), manifest_entries=[],
                              manifest_truncated=True))

    def do_POST(self):
        self.server.posts += 1
        mode = self.server.mode
        if self.headers.get("Authorization") != "Bearer " + TOKEN:
            return self.send({}, 401)
        if self.path.endswith("/verify"):
            checks = dict(required=2, confirmed=2, verified=1, missing=0, unreachable=1,
                          corrupt=0, unknown=0, authentication_failed=0, below_requirement=1)
            return self.send(dict(file_id=FILE, status="VALID", replicas=checks,
                                  verified_chunks=1, total_chunks=1, message="readable"))
        if mode == "upload_stall":
            self.server.resume.wait(5)
            return
        if mode == "close":
            return
        data = self.rfile.read(int(self.headers["Content-Length"]))
        if mode == "unauthorized":
            return self.send({}, 401)
        if data != b"abc" or self.headers["x-expected-digest"] != DIGEST:
            return self.send({}, 400)
        self.server.started.set()
        if mode == "lost":
            return
        if mode == "pause":
            self.server.resume.wait(5)
            return
        if mode == "bad_commit":
            return self.send(dict(METADATA, state="RECEIVING"), 201)
        self.send(METADATA, 201)


class ClientTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        root = Path(tmp.name)
        def openssl(*args):
            sp.run(["openssl", *args], cwd=root, check=True, capture_output=True)
        key = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-noenc"]
        for name in ["ca", "other"]:
            openssl("req", "-x509", *key, "-keyout", name+".key", "-out", name+".pem",
                    "-subj", "/CN="+name, "-addext", "basicConstraints=critical,CA:TRUE")
        openssl("req", "-new", *key, "-keyout", "leaf.key", "-out", "req", "-subj", "/CN=leaf")
        (root/"extensions").write_text("subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n")
        openssl("x509", "-req", "-in", "req", "-CA", "ca.pem", "-CAkey", "ca.key",
                "-out", "leaf.pem", "-extfile", "extensions")
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.minimum_version = ssl.TLSVersion.TLSv1_3
        tls.load_cert_chain(root/"leaf.pem", root/"leaf.key")
        cls.ca = root/"ca.pem"
        cls.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        cls.server.socket = tls.wrap_socket(cls.server.socket, server_side=True)
        cls.origin = f"https://127.0.0.1:{cls.server.server_port}"
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.addClassCleanup(cls.server.server_close)
        cls.addClassCleanup(cls.server.shutdown)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cfg = self.root/"config.toml"
        self.dest = self.root/"destination"
        self.src = self.root/"example"
        self.src.write_bytes(b"abc")
        self.cmd = [BINARY, "--config", self.cfg, "--json"]
        self.server.mode = "normal"
        self.server.paths = []
        self.server.posts = 0
        self.server.leaked = False
        self.server.resume = threading.Event()
        self.server.started = threading.Event()
        self.addCleanup(self.server.resume.set)
        self.invoke("init", "--endpoint", self.origin, "--ca-cert", self.ca)
        self.invoke("login", "--token-stdin", data=TOKEN)
        self.credential, = self.root.glob("*.credential")

    def invoke(self, *args, code=0, data="", env=None):
        p = sp.run([*self.cmd, *args], input=data.encode(), cwd=self.root, capture_output=True,
                   timeout=10, env=env)
        self.assertNotIn(TOKEN.encode(), p.stderr+p.stdout)
        self.assertEqual(p.returncode, code, (args, p.stderr))
        self.assertFalse(p.stdout if code else p.stderr)
        return json.loads(p.stderr if code else p.stdout)

    def test_credentials_and_profiles(self):
        self.assertNotIn(TOKEN, self.cfg.read_text())
        for file in [self.cfg, self.credential]:
            self.assertEqual(file.stat().st_mode & 0o777, 0o600)
        self.invoke("login", "--token-stdin", data="wrong-secret", code=3)
        self.invoke("doctor")
        self.invoke("init", "--profile", "two", "--endpoint", self.origin,
                    "--ca-cert", self.ca, "--timeout", "12")
        self.invoke("doctor", "--profile", "two", code=3)
        self.assertEqual(self.invoke("config", "get", "timeout", "--profile", "two"), 12)
        env = dict(os.environ, MESHDRIVE_TIMEOUT="14")
        self.assertEqual(self.invoke("config", "get", "timeout", env=env), 14)
        self.assertEqual(self.invoke("--timeout", "22", "config", "get", "timeout", env=env), 22)
        self.invoke("config", "set", "timeout", "19")
        self.assertEqual(self.invoke("config", "get", "timeout"), 19)
        original = self.cfg.read_bytes()
        self.invoke("config", "set", "endpoint", "http://localhost", code=2)
        self.assertEqual(self.cfg.read_bytes(), original)
        self.invoke("--endpoint", "https://localhost", "doctor", code=3)
        self.invoke("--ca-cert", self.ca.with_name("other.pem"), "doctor", code=3)
        self.credential.chmod(0o644)
        self.invoke("status", code=6)
        self.credential.chmod(0o600)
        alias = self.root/"link"
        alias.symlink_to(self.credential)
        self.invoke("login", "--token-file", alias, code=6)
        os.link(self.credential, self.root/"second")
        self.invoke("logout", code=6)
        self.assertTrue(self.credential.exists())

    def test_interactive_hidden_input(self):
        import pty
        import select
        import termios
        import sys
        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        # Acquire a controlling terminal in a fresh interpreter, outside
        # the multithreaded TLS fixture process.
        setup = ("import fcntl,os,sys,termios; os.setsid(); "
                 "fcntl.ioctl(0,termios.TIOCSCTTY,0); os.execv(sys.argv[1],sys.argv[1:])")
        with sp.Popen([sys.executable, "-c", setup, BINARY, "--config", self.cfg, "login"],
                      stdin=slave, stdout=slave, stderr=slave) as p:
            try:
                self.assertTrue(select.select([master], [], [], 5)[0])
                text = os.read(master, 4096)
                for _ in range(100):
                    if not termios.tcgetattr(slave)[3] & termios.ECHO:
                        break
                    time.sleep(.01)
                self.assertFalse(termios.tcgetattr(slave)[3] & termios.ECHO)
                os.write(master, TOKEN.encode()+b"\n")
                self.assertEqual(p.wait(timeout=5), 0)
                while select.select([master], [], [], .05)[0]:
                    text += os.read(master, 4096)
                self.assertNotIn(TOKEN.encode(), text)
                self.assertTrue(termios.tcgetattr(slave)[3] & termios.ECHO)
            finally:
                if p.poll() is None:
                    p.kill()

    def test_local_write_failure(self):
        import sys
        self.dest.write_bytes(b"preserved")
        before = set(self.root.iterdir())
        setup = ("import resource,signal,sys,os; "
                 "resource.setrlimit(resource.RLIMIT_FSIZE,(1,1)); "
                 "signal.signal(signal.SIGXFSZ, signal.SIG_IGN); "
                 "os.execv(sys.argv[1],sys.argv[1:])")
        result = sp.run([sys.executable, "-c", setup, *self.cmd, "download", FILE,
                         "--output", self.dest, "--overwrite"], capture_output=True, timeout=8)
        self.assertEqual(result.returncode, 6, result.stderr)
        self.assertEqual(self.dest.read_bytes(), b"preserved")
        self.assertEqual(set(self.root.iterdir()), before)

    def test_output_and_injection(self):
        self.server.mode = "control"
        for quiet in [False, True]:
            flags = ["--quiet"] if quiet else ["--no-color"]
            p = sp.run([BINARY, "--config", self.cfg, *flags, "inspect", FILE],
                       capture_output=True, check=True, timeout=5)
            self.assertEqual(bool(p.stdout), not quiet)
            self.assertFalse(p.stderr)
            self.assertNotIn(b"\x1b", p.stdout)
        self.server.mode = "echo"
        self.invoke("inspect", FILE, code=1)

    def test_protocol_boundaries(self):
        for mode, code, error in [("old",1,"protocol"), ("redirect",1,"invalid_response"),
                                 ("forbidden",3,"forbidden"), ("malformed",1,"invalid_response"),
                                 ("unexpected",1,"invalid_response"), ("big",1,"invalid_response"),
                                 ("big_error",1,"invalid_response"), ("slow",4,"timeout")]:
            self.server.mode = mode
            self.assertEqual(self.invoke("status", "--timeout", "1", code=code)["error"], error)
        self.assertNotIn("/trap", self.server.paths)
        self.assertFalse(self.server.leaked)

    def test_tls_and_connection_errors(self):
        for host, ca in [(self.origin.replace("127.0.0.1","localhost"), self.ca),
                         (self.origin, self.ca.with_name("other.pem"))]:
            self.assertEqual(self.invoke("login", "--endpoint", host, "--ca-cert", ca,
                             "--token-stdin", data=TOKEN, code=4)["error"], "tls")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.invoke("login", "--endpoint", f"https://127.0.0.1:{sock.getsockname()[1]}",
                        "--token-stdin", data=TOKEN, code=4)

    def test_lost_ack_and_early_close(self):
        for i, mode in enumerate(["normal","lost","bad_commit","close","unauthorized"], 1):
            self.server.mode = mode
            code = {"normal":0, "unauthorized":3}.get(mode, 7)
            self.invoke("upload", self.src, code=code)
            self.assertEqual(self.server.posts, i)

    def test_upload_stall_is_uncertain(self):
        with self.src.open("wb") as source:
            source.truncate(16*1024*1024)
        self.server.mode = "upload_stall"
        self.invoke("upload", self.src, "--timeout", "1", code=7)
        self.assertEqual(self.server.posts, 1)

    def test_degraded_readability(self):
        p = sp.run([*self.cmd, "verify", FILE], timeout=5, capture_output=True)
        self.assertEqual(p.returncode, 8)
        self.assertEqual(json.loads(p.stdout)["replicas"]["below_requirement"], 1)
        self.assertFalse(p.stderr)

    def test_config_lock_and_bad_token_file(self):
        import fcntl
        fd = os.open(self.root, os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            self.invoke("config", "set", "timeout", "8", code=6)
        finally:
            os.close(fd)
        self.assertEqual(self.invoke("config", "get", "timeout"), 60)
        self.src.chmod(0o644)
        self.invoke("login", "--token-file", self.src, code=6)
        self.src.chmod(0)
        if os.geteuid() != 0:
            self.invoke("upload", self.src, code=6)

    def test_parent_substitution(self):
        self.server.mode = "race"
        parent = self.root/"folder"
        parent.mkdir()
        other = self.root/"replacement"
        other.mkdir()
        with sp.Popen([*self.cmd,"download",FILE,"--output",parent/"out"],
                      stdout=sp.PIPE, stderr=sp.PIPE) as proc:
            self.assertTrue(self.server.started.wait(4))
            original = self.root/"original"
            parent.rename(original)
            parent.symlink_to(other)
            self.server.resume.set()
            _, err = proc.communicate(timeout=5)
            self.assertEqual(proc.returncode, 0, err)
            self.assertEqual((original/"out").read_bytes(), b"abc")
            self.assertFalse(list(other.iterdir()))
        self.invoke("download", FILE, "--output", parent/"out", code=6)

    def test_publication(self):
        self.dest.write_bytes(b"keep")
        self.invoke("download", FILE, "--output", self.dest, code=6)
        link = self.root/"link"
        link.symlink_to(self.dest)
        self.invoke("download", FILE, "--output", link, "--overwrite", code=6)
        self.invoke("download", FILE, "--output", self.root/"missing/file", code=6)
        self.server.mode = "unsafe"
        self.invoke("download", FILE, code=2)
        names = set(self.root.iterdir())
        for mode in ["truncated","trailing","corrupt","stall"]:
            self.server.mode = mode
            self.invoke("download", FILE, "--output", self.dest, "--overwrite", "--timeout", "1",
                        code=4 if mode=="stall" else 5)
            self.assertEqual(self.dest.read_bytes(), b"keep")
            self.assertEqual(set(self.root.iterdir()), names)
        self.server.mode = "normal"
        self.invoke("download", FILE, "--output", self.dest, "--overwrite")
        self.assertEqual(self.dest.read_bytes(), b"abc")

    def interrupt(self, action, race=False):
        self.server.mode = "race" if race else "pause"
        args = ["upload", self.src] if action == "upload" else ["download", FILE, "--output", self.dest]
        if not race:
            self.dest.write_bytes(b"keep")
            if action=="download":
                args.append("--overwrite")
        names = set(self.root.iterdir()) | {self.dest}
        with sp.Popen([*self.cmd, *args], stdout=sp.PIPE, stderr=sp.PIPE) as p:
            self.assertTrue(self.server.started.wait(4))
            if race:
                self.dest.write_bytes(b"keep")
                self.server.resume.set()
            else:
                p.send_signal(signal.SIGINT)
            out, err = p.communicate(timeout=5)
            self.assertFalse(out)
            self.assertEqual(p.returncode, 6 if race else 130, err)
            self.assertEqual(json.loads(err)["exit"], p.returncode)
        self.assertEqual(self.dest.read_bytes(), b"keep")
        self.assertEqual(set(self.root.iterdir()), names)

    def test_concurrent_creation(self):
        self.interrupt("download", True)

    def test_cancel_download(self):
        self.interrupt("download")

    def test_cancel_awaiting_commit(self):
        self.interrupt("upload")


if __name__ == "__main__":
    unittest.main(verbosity=2)
