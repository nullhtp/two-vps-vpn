"""Test the release archive with the real platform loader and with an offline rollback."""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from app_release import GitHub, credential
from app_update import AppUpdates, launch
from app_version import VERSION
from controller import prepare_state

# Earlier launchers have no updater. Simulate an older updater-capable launcher
# and install the actual release binary into a separate private state directory.
BASELINE = "v0.0.1"


def main():
    if sys.argv[1] == "bootstrap":
        import app_update

        app_update.VERSION = BASELINE
        sys.argv.pop(1)
        launch(lambda: sys.exit("The synthetic launcher only handles --version."))
        return
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "state"
        prepare_state(root)
        manager = AppUpdates(root, BASELINE)
        if sys.argv[1] == "--published":
            github = GitHub(credential())
        else:
            from test_guided_recovery import LocalGitHub

            github = LocalGitHub(manager.label, VERSION, Path(sys.argv[1]).read_bytes())
        reviewed = github.latest(manager.label)
        assert reviewed.version == VERSION
        manager.apply(github, reviewed, BASELINE)
        launcher = [sys.executable, "-B", __file__, "bootstrap"]
        env = {
            k: v
            for k, v in os.environ.items()
            if k not in ("TVPN_MANAGED_CHILD", "TVPN_LAUNCHER_VERSION")
        }

        def run(flag):
            return subprocess.check_output(
                [*launcher, "--state-dir", str(root), flag], text=True, env=env, timeout=60
            ).strip()

        assert run("--version") == VERSION
        assert BASELINE in run("--rollback-app")
        assert run("--version") == BASELINE
        print(
            f"{manager.label}: installed {VERSION}, launched the native program and restored the original launcher offline."
        )


if __name__ == "__main__":
    main()
