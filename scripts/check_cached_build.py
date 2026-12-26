#!/usr/bin/env python3
"""Prove that the caches do not change the firmware: build `default` twice.

The first build uses everything a normal build may reuse: the build directory,
the SCons cache and ccache. The second starts with an empty build directory and
uses neither cache. Both use CRUST_CHECK_BUILD=1. The BIN and ELF must be equal.

Run it once per integration step from the root of the checkout under test, with
`pio` on PATH. Exit 0: equal. Exit 1: different, both builds are kept. Exit 2: a
build failed.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from link_map import checked_map
from pio_check import pio_python

BUILD = Path(".pio/build")
FILES = ("firmware.bin", "firmware.elf")


def build(jobs, **environment):
    command = ["pio", "run", "--disable-auto-clean", "-e", "default", "-j", str(jobs)]
    code = subprocess.run(command, env={**os.environ, "CRUST_CHECK_BUILD": "1", **environment}).returncode
    if code:
        print(f"build failed with exit {code}", file=sys.stderr)
    return code == 0


def compare(cached, clean):
    tool = Path(__file__).with_name("compare_firmware.py")
    python = pio_python()  # It has the ELF reader.
    return [subprocess.run([python, str(tool), str(cached / name), str(clean / name)]).returncode
            for name in FILES]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--jobs", "-j", type=int, default=2)
    args = parser.parse_args()
    if "PLATFORMIO_BUILD_DIR" in os.environ:
        parser.error("unset PLATFORMIO_BUILD_DIR: the build path is part of the image")
    aside, clean = BUILD.with_name("build-cached"), BUILD.with_name("build-clean")
    for path in (aside, clean):
        if path.exists():
            parser.error(f"{path} is left from an earlier run; look at it, then remove it")
    if not build(args.jobs):
        return 2
    # The image contains the build path, so the clean build needs the same one.
    BUILD.rename(aside)
    try:
        with tempfile.TemporaryDirectory() as empty:
            built = build(args.jobs, CRUST_CCACHE="0", PLATFORMIO_BUILD_CACHE_DIR=empty)
    finally:
        if BUILD.exists():
            BUILD.rename(clean)
        aside.rename(BUILD)
    if not built:
        return 2
    try:
        for directory in (BUILD, clean):
            checked_map(directory / "default/firmware.elf")
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    codes = compare(BUILD / "default", clean / "default")
    if any(codes):
        print(f"The cached build in {BUILD} differs from the clean build in {clean}", file=sys.stderr)
        return 1
    shutil.rmtree(clean)
    print("cached build equals clean build")
    return 0


if __name__ == "__main__":
    sys.exit(main())
