"""Host lane for FONTPACK1. Use --c3 to include the standalone RV32 data object."""

import argparse
import os
import subprocess
import tempfile
from pathlib import Path

import c3
import instrument
import prepare
import proof
from corpus import faces


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--c3", action="store_true")
    parser.add_argument("--faults", action="store_true")
    args = parser.parse_args()
    if not __debug__:
        parser.error("the oracle requires Python assertions")
    cache = args.out.resolve()
    cache.mkdir(parents=True, exist_ok=True)
    os.environ.setdefault("CARGO_TARGET_DIR", str(cache/"cargo"))
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        run(args, Path(tmp), cache)


def run(args, out, cache):
    fonts = list(faces())
    prepare.generate(out, fonts)
    proof.build(fonts, out, cache/"model")
    if args.c3:
        c3.verify(out, fonts, args.faults)
    instrument.compile_host(out)
    subprocess.run([out/"probe", "--test-threads=1"], cwd=out, check=True)
    if args.faults:
        import faults
        faults.check(out, fonts)


if __name__ == "__main__":
    main()
