"""Build the pinned programs and start both native client engines on the runner."""

import base64
import json
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from assets import ensure, local_binary


def main():
    with tempfile.TemporaryDirectory() as directory:
        bins = ensure(Path(directory) / "cache")
        subprocess.run([local_binary(bins, "xray-local"), "version"], check=True)
        probe = local_binary(bins, "probe")
        keys = json.loads(subprocess.check_output([probe, "keygen"]))
        assert len(base64.b64decode(keys["public"], validate=True)) == 32
        private = base64.b64decode(keys["private"], validate=True).hex()
        job = dict(
            Addresses=["10.91.73.2"],
            DNS=["1.1.1.1"],
            MTU=1280,
            UAPI=f"private_key={private}\n",
            Targets=[],
        )
        run = subprocess.run([probe], input=json.dumps(job), capture_output=True, text=True)
        # The target check runs after the userspace VPN interface has started.
        if run.returncode != 1 or "no internet test sites were specified" not in run.stderr:
            raise RuntimeError("The native AmneziaWG client did not initialize: " + run.stderr)
        print("Both native client programs started.")


if __name__ == "__main__":
    main()
