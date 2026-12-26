"""J5D renderer requests and complete SPI transcripts through deep sleep."""
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile


# Hash raw --full output, including wait and command ordering and all plane bytes.
CASES = [
    ("c3_single", "uc8253", "panel", "ef925ee8cc38646825c229de337ab25f8e1b8ba7de77bff539868b71348a43c0"),
    ("x4pro_dual", "ssd1677", "panel-x4", "6733d0a96a46661d102a1d56a3629803f3cfeda7732020311f85658c559d41f1"),
    ("a4_single", "uc8279c", "panel-a4", "d96a2b4dd4324968053dea7026c12f3889e4cd64ee84334cb30debd6bb76d44e"),
]


def check(renderer, directory):
    for profile, controller, mode, expected in CASES:
        commands = subprocess.check_output([renderer, mode])
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "requests"
            script.write_bytes(commands)
            runner = directory / f"display_trace_{profile}"
            wire = subprocess.check_output([runner, controller, script, "--full"])
        steps = [line[5:] for line in wire.splitlines() if line.startswith(b"step ")]
        if steps != commands.splitlines() or steps[-1:] != [b"sleep"] or b"fnv1a64=" in wire:
            raise SystemExit(f"{profile} incomplete trace")
        if wire.count(b"gray.window accepted=0") != 2:
            raise SystemExit(f"{profile} refusal mismatch")
        actual = hashlib.sha256(wire).hexdigest()
        if actual != expected:
            raise SystemExit(f"{profile} wire mismatch, {len(wire)} bytes, SHA-256 {actual}")


if __name__ == "__main__":
    check(sys.argv[1], Path(sys.argv[2]))
