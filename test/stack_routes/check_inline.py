"""Run one full stack audit with seeded inline frame losses."""
import argparse
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elf", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--wrong-line", action="store_true")
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    log = args.out / "faults.jsonl"
    log.write_text("")
    env = dict(os.environ, AUDIT_FAULT_SEED=str(args.seed), AUDIT_FAULT_LOG=str(log),
               AUDIT_WRONG_LINE="1" if args.wrong_line else "")
    here = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory() as folder:
        prefix = str(Path(folder) / "test-")
        for name in ("objdump", "nm", "readelf", "size", "addr2line"):
            real = shutil.which(args.tool_prefix + name)
            if not real:
                parser.error(f"missing {args.tool_prefix}{name}")
            command = [real]
            if name == "addr2line":
                env["AUDIT_REAL_ADDR2LINE"] = real
                command = [sys.executable, str(here / "fake_addr2line.py")]
            wrapper = Path(prefix + name)
            wrapper.write_text('#!/bin/sh\nexec ' + shlex.join(command) + ' "$@"\n')
            wrapper.chmod(0o700)
        return subprocess.call([sys.executable, here / "audit.py", "--elf", args.elf,
                                "--out", args.out, "--tool-prefix", prefix], env=env)


if __name__ == "__main__":
    sys.exit(main())
