#!/usr/bin/env python3
"""Check gh release view JSON on stdin and list built assets still needed, one per line."""
import argparse
import json
from pathlib import Path
import re
import sys


DEVICES = (
    "x3-x4", "sticky", "x4pro", "x4c", "papermono", "metalio_eink4",
    "eego_a4", "picco", "onepage", "ws397",
)


def plan(tag, existing, directory):
    """Emit good uploads even if another build failed. Report gaps separately."""
    names = [f"crust-{tag}-{device}.bin" for device in DEVICES] + ["LICENSE"]
    built = set()
    failed = False
    for path in directory.iterdir():
        if path.name not in names or path.is_symlink() or not path.is_file() or not path.stat().st_size:
            print(f"::error::Unexpected or invalid release file {path.name!r}", file=sys.stderr)
            failed = True
        else:
            built.add(path.name)
    for name in names:
        if name in existing:
            continue
        if name in built:
            print(directory / name)
        else:
            print(f"::error::Missing release asset {name}", file=sys.stderr)
            failed = True
    return failed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("directory", type=Path, nargs="?", help="omit to check release eligibility only")
    args = parser.parse_args()
    release = json.load(sys.stdin)
    if (not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+-crust\.[0-9]+", args.tag)
            or release["tagName"] != args.tag or release["isDraft"] is not False
            or release["isPrerelease"] is not False or not release["publishedAt"]):
        parser.error("Expected a published final release for the requested tag")
    if args.directory:
        return plan(args.tag, {asset["name"] for asset in release["assets"]}, args.directory)


if __name__ == "__main__":
    sys.exit(main())
