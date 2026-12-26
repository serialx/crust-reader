#!/usr/bin/env python3
"""Rebuild gh_release after Rust-only edits in an existing checkout."""

import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]

# Use the project's pre-build scripts (including Cargo and EH filtering)
# and PlatformIO's actual link and image actions, with the old native objects.
POST_SCRIPT = """
Import("env")

def relink(source, target, env):
    for suffix in (".elf", ".bin"):
        node = env.File("$BUILD_DIR/${PROGNAME}" + suffix)
        if not node.has_builder():
            raise RuntimeError("missing PlatformIO action for " + str(node))
        node.build()

env.AddCustomTarget("relink_rust", None, relink)
"""


def main():
    build = ROOT / ".pio/build/gh_release"
    if not all((build / name).is_file() for name in ("firmware.elf", "firmware.bin", "firmware.map")):
        raise SystemExit("Run a full pio run -e gh_release first")
    config = (ROOT / "platformio.ini").read_text()
    marker = "[env:gh_release]\n"
    if config.count(marker) != 1:
        raise SystemExit("Cannot find unique gh_release environment")
    with tempfile.TemporaryDirectory() as directory:
        post = Path(directory) / "relink.py"
        post.write_text(POST_SCRIPT)
        ini = Path(directory) / "platformio.ini"
        ini.write_text(config.replace(marker, marker + f"extra_scripts =\n  ${{base.extra_scripts}}\n  post:{post}\n"))
        result = subprocess.run(
            ["pio", "run", "--disable-auto-clean", "-c", str(ini), "-e", "gh_release",
             "-j", "6", "-t", "relink_rust"],
            cwd=ROOT, env={**os.environ, "CARGO_BUILD_JOBS": "4"})
        return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
