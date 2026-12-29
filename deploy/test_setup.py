"""Disposable native onboarding integration. Run from the workspace as a regular user."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess as sp
import sys
import tempfile
import time
import unittest


def fingerprint(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Onboarding(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="meshdrive-onboarding-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.home = self.root / "admin"
        self.home.mkdir()
        self.coord = self.home / ".local/share/meshdrive/coordinator"
        self.env = dict(
            os.environ,
            RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
            CARGO_HOME=os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")),
        )
        # Never control the invoking user's service manager. Real daemons run
        # directly below. The systemd runtime test is a separate Fedora check.
        stub = self.root / "systemctl"
        stub.write_text('#!/bin/sh\necho "$@" >> "$HOME/systemctl.calls"\n')
        stub.chmod(0o700)
        self.env["PATH"] = str(self.root) + ":" + self.env["PATH"]

    def setup(self, home, *args, answers="", fail=False, env=None):
        proc = sp.run(
            [sys.executable, "deploy/setup.py", *args],
            text=True,
            input=answers,
            capture_output=True,
            env=dict(env or self.env, HOME=str(home)),
            timeout=300,
        )
        self.assertEqual(proc.returncode != 0, fail, proc.stderr[-1000:])
        return proc.stdout + proc.stderr

    def launch(self, home, role):
        data = home / ".local/share/meshdrive" / role
        self.setup(home, "preflight", role)
        proc = sp.Popen(
            [home / ".local/lib/meshdrive" / role / "daemon", data / "config.toml"],
            stdout=sp.DEVNULL,
            stderr=sp.DEVNULL,
        )
        self.addCleanup(self.stop, proc)
        for _ in range(50):
            self.assertIsNone(proc.poll(), "Daemon exited. Check ports 9443 and 9444.")
            ready = sp.run(
                [sys.executable, "deploy/setup.py", "status", role],
                capture_output=True,
                env=dict(self.env, HOME=str(home)),
                timeout=10,
            )
            if b"Local readiness: True" in ready.stdout:
                return proc
            time.sleep(0.1)
        self.fail("Not ready")

    def stop(self, proc):
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=20)

    def cli(self, *args, fail=False):
        cmd = [
            self.home / ".local/lib/meshdrive/coordinator/meshdrive",
            "--config",
            self.home / "profile/config.toml",
            "--json",
        ]
        result = sp.run(cmd + list(args), capture_output=True, timeout=45)
        self.assertEqual(result.returncode != 0, fail, result.stderr[:300])
        if not fail:
            return json.loads(result.stdout)

    def test_private_endpoint_configuration(self):
        admin = self.home
        # Exercise LAN configuration without binding a LAN interface.
        self.setup(admin, "install", "node")
        self.setup(
            admin,
            "request",
            answers=f"desk\nrack\n192.168.1.22\n1\n{admin}/disk\nyes\n",
        )
        request = admin / ".local/share/meshdrive/node/request.json"
        self.setup(admin, "install", "coordinator")
        self.setup(admin, "init")
        fp = fingerprint(request)
        self.setup(admin, "approve", request, fp, answers="192.168.1.23\n", fail=True)
        for _ in range(2):
            self.setup(admin, "approve", request, fp, answers="192.168.1.22\n")
        config = (self.coord / "config.toml").read_text()
        self.assertEqual(config.count("192.168.1.22:9444"), 1)
        self.assertIn('bind_addr="127.0.0.1:9443"', config)
        reply = self.coord / "reviews" / fp / "response.json"
        self.setup(admin, "finish", reply, fingerprint(reply))
        self.assertIn("private_lan=true", (request.parent / "config.toml").read_text())
        self.launch(admin, "coordinator")

    def test_install_and_enroll_seven(self):
        admin = self.home
        self.assertIn(
            "Missing",
            self.setup(
                admin, "install", "node", fail=True, env=dict(self.env, PATH="")
            ),
        )
        self.setup(admin, "install", "coordinator")
        self.setup(admin, "init")
        master = fingerprint(self.coord / "master.key")
        self.setup(admin, "init")
        self.assertEqual(master, fingerprint(self.coord / "master.key"))
        coordinator = self.launch(admin, "coordinator")
        self.cli(
            "init",
            "--endpoint",
            "https://127.0.0.1:9443",
            "--ca-cert",
            self.coord / "ca.pem",
        )
        self.cli("login", "--token-file", self.coord / "state/admin.token")
        self.assertEqual(self.cli("status")["cluster"]["total_nodes"], 0)
        homes = []
        processes = {}
        for i in range(1, 8):
            home = self.root / f"device{i}"
            home.mkdir()
            homes.append(home)
            self.setup(home, "install", "node")
            self.assertTrue(
                (home / ".config/systemd/user/meshdrive-node.service").exists()
            )
            volume = home / "disk"
            ip = f"127.0.0.{i}"
            node = home / ".local/share/meshdrive/node"

            def answers(quota=1):
                return f"desk{i}\nrack{i}\n{ip}\n{quota}\n{volume}\nyes\n"

            if i == 1:
                self.setup(home, "request", answers=answers(0), fail=True)
                volume.mkdir(mode=0o700)
                marker = volume / ".meshdrive-node-id"
                marker.write_text("existing")
                self.setup(home, "request", answers=answers(), fail=True)
                self.assertEqual(marker.read_text(), "existing")
                marker.unlink()
                volume.chmod(0o755)
                self.setup(home, "request", answers=answers(), fail=True)
                volume.chmod(0o700)
                self.setup(
                    home, "request", answers=answers().replace("yes", "no"), fail=True
                )
                self.assertFalse(node.exists())
            self.setup(home, "request", answers=answers())
            req = node / "request.json"
            identity = json.loads(req.read_text())["device"]["id"]
            private_key = fingerprint(node / "server.key")
            self.setup(home, "request")
            if i == 1:
                self.setup(admin, "approve", req, "0" * 64, fail=True)
                expired = self.root / "expired.json"
                expired.write_text(
                    json.dumps(dict(json.loads(req.read_text()), created=1))
                )
                self.assertIn(
                    "Expired",
                    self.setup(
                        admin, "approve", expired, fingerprint(expired), fail=True
                    ),
                )
                self.setup(admin, "reject", req, fingerprint(req))
                self.setup(admin, "approve", req, fingerprint(req), fail=True)
                self.setup(home, "request", "--refresh")
            fp = fingerprint(req)
            response = self.setup(admin, "approve", req, fp, answers=ip + "\n")
            self.setup(admin, "approve", req, fp)
            self.assertNotIn("PRIVATE KEY", response)
            reply = self.coord / "reviews" / fp / "response.json"
            self.assertNotIn("PRIVATE KEY", reply.read_text())
            self.setup(home, "finish", reply, "0" * 64, fail=True)
            if i == 1:
                # Resume after publication of the CA but before config and verifier.
                (node / "ca.pem").write_text(json.loads(reply.read_text())["ca"])
                self.assertIn("awaiting a response", self.setup(home, "status", "node"))
            self.setup(home, "finish", reply, fingerprint(reply))
            self.setup(home, "finish", reply, fingerprint(reply))
            self.assertEqual(private_key, fingerprint(node / "server.key"))
            if i == 1:
                self.assertIn("Already installed", self.setup(home, "install", "node"))
                self.setup(home, "update", "node")
                volume.rename(home / "unmounted")
                self.setup(home, "preflight", "node", fail=True)
                self.assertFalse(volume.exists())
                (home / "unmounted").rename(volume)
                self.assertEqual(private_key, fingerprint(node / "server.key"))
            processes[identity] = self.launch(home, "node")
            self.assertEqual(
                (volume / ".meshdrive-node-id").read_text().strip(), identity
            )
            self.assertEqual(self.cli("status")["cluster"]["total_nodes"], i - 1)
            register = (
                "nodes",
                "register",
                identity,
                "--url",
                f"https://{ip}:9444",
                "--name",
                f"desk{i}",
                "--failure-domain",
                f"rack{i}",
                "--credential-ref",
                self.coord / "state/credentials" / identity,
            )
            self.assertEqual(self.cli(*register)["node_id"], identity)
            self.cli(*register, fail=True)
        snapshot = self.cli("status")["cluster"]
        self.assertEqual(snapshot["eligible_nodes"], 7)
        self.assertEqual(snapshot["pool"]["configured_bytes"], 7_000_000_000)
        source = self.root / "probe"
        source.write_bytes(os.urandom(100000))
        file = self.cli("upload", source)["file_id"]
        with sqlite3.connect(
            (self.coord / "state/metadata.db").as_uri() + "?mode=ro", uri=True
        ) as db:
            owners = list(
                db.execute("SELECT node_id,generation_id FROM durable_replicas")
            )
        db.close()
        self.assertEqual(len(set(owners)), 2)
        victim, generation = owners[0]
        host = homes[list(processes).index(victim)]
        managed = sum(p.stat().st_size for p in (host / "disk").rglob("*.mchk"))
        self.assertGreater(managed, 0)
        self.assertIn(
            f"Managed .mchk bytes (local scan): {managed}",
            self.setup(host, "status", "node"),
        )
        self.stop(processes[victim])
        self.cli("download", file, "--output", self.root / "out")
        self.assertEqual(fingerprint(source), fingerprint(self.root / "out"))
        processes[victim] = self.launch(host, "node")
        self.assertEqual((host / "disk/.meshdrive-node-id").read_text().strip(), victim)
        self.stop(coordinator)
        self.launch(admin, "coordinator")
        self.assertEqual(self.cli("status")["cluster"]["total_nodes"], 7)
        self.cli("nodes", "drain", victim)
        for _ in range(60):
            if self.cli("nodes", "drain-status", victim)["safe_to_retire"]:
                break
            time.sleep(1)
        else:
            self.fail("Repair did not complete")
        with sqlite3.connect(
            (self.coord / "state/metadata.db").as_uri() + "?mode=ro", uri=True
        ) as db:
            live = db.execute(
                "SELECT node_id FROM durable_replicas WHERE generation_id=? AND node_id!=? AND observation='VALID'",
                (generation, victim),
            ).fetchall()
            self.assertGreaterEqual(len(live), 2)
            self.assertEqual(db.execute("pragma integrity_check").fetchall(), [("ok",)])
            self.assertFalse(db.execute("pragma foreign_key_check").fetchall())
        db.close()
        self.stop(processes[victim])
        self.setup(host, "uninstall", "node", answers="uninstall\n")
        self.assertTrue((host / "disk/.meshdrive-node-id").exists())
        self.assertTrue((host / ".local/share/meshdrive/node/server.key").exists())
        self.assertFalse((host / ".local/lib/meshdrive/node").exists())


if __name__ == "__main__":
    unittest.main()
