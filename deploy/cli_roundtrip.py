"""Upload and retrieve one file using the selected MeshDrive profile."""
import filecmp
import json
import subprocess
import sys
from pathlib import Path


def roundtrip(command, source, output):
    def invoke(*args):
        result = subprocess.run([*command, "--json", *args], capture_output=True,
                                stdin=subprocess.DEVNULL, timeout=300)
        if result.returncode:
            raise RuntimeError(f"{args[0]} failed with exit {result.returncode}")
        return json.loads(result.stdout)

    uploaded = invoke("upload", source, "--replicas", "2")
    if uploaded["state"] != "COMMITTED":
        raise RuntimeError("missing authoritative commitment")
    identity = uploaded["file_id"]
    result = invoke("download", identity, "--output", output)
    if not result["verified"] or not filecmp.cmp(source, output, shallow=False):
        raise RuntimeError("download mismatch")
    if invoke("verify", identity)["status"] != "VALID":
        raise RuntimeError("remote verification failed")
    return identity


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: python3 deploy/cli_roundtrip.py SOURCE NEW_DESTINATION")
    try:
        print(roundtrip(["meshdrive"], Path(sys.argv[1]), Path(sys.argv[2])))
    except (RuntimeError, OSError, subprocess.TimeoutExpired, ValueError, KeyError) as error:
        sys.exit(str(error))
