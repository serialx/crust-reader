#!/usr/bin/env python3
"""Report development growth since the first recorded step or check the ten release files.

Use 'step FOLDER' before confirming the next step and add '--record STEP'
to append it. Repeating that command verifies and displays the same step.
Development deltas are a proxy. Only release files are checked against a ceiling.
"""
import argparse
from pathlib import Path
import re
import sys

HISTORY = Path(__file__).with_suffix(".tsv")
DECISION = HISTORY.parents[1] / "docs/decisions/05-budgets.md"
HEADER = "step\tprofile\tbytes"


def limits(path):
    """Read the whole table. Never silently drop a malformed board row."""
    lines = path.read_text().splitlines()
    first = lines.index("| Board | 2.1.0-crust.9 release file | Published B | Ceiling B |") + 2
    result = {}
    for line in lines[first:]:
        if not line.strip():
            break
        row = re.fullmatch(r"\| [^|]+ \| `(crust-2\.1\.0-crust\.9-([\w-]+)\.bin)` \| "
                           r"(\d{1,3}(?:,\d{3})*) \| (\d{1,3}(?:,\d{3})*) \|", line)
        if not row or row[2] in result:
            raise ValueError(f"Invalid or repeated budget row in {path}: {line}")
        published, ceiling = (int(n.replace(",", "")) for n in row.group(3, 4))
        if not 0 < published <= ceiling:
            raise ValueError(f"Invalid budget in {path}: {line}")
        result[row[2]] = row[1], published, ceiling
    if len(result) != 10 or "x3-x4" not in result:
        raise ValueError(f"Expected ten release files including X3/X4 in {path}")
    return result


def size(path):
    if not path.is_file() or not path.stat().st_size:
        raise ValueError(f"Missing or empty image: {path}")
    return path.stat().st_size


def release(folder, budgets):
    print("file\tbytes\tceiling\tremaining")
    over = False
    for name, _, ceiling in budgets.values():
        value = size(folder / name)
        print(name, value, ceiling, ceiling - value, sep="\t")
        over |= value > ceiling
    return int(over)


def history(path, profiles):
    if not path.exists():
        return {}
    text = path.read_text()
    if not text.endswith("\n"):
        raise ValueError(f"Missing final newline in {path}")
    lines = text.splitlines()
    if not lines or lines[0] != HEADER:
        raise ValueError(f"Expected {HEADER!r} in {path}")
    steps = {}
    for line in lines[1:]:
        step, profile, value = line.split("\t")
        step, value = int(step), int(value)
        if step < max(steps, default=1) or value <= 0 or profile in steps.get(step, {}):
            raise ValueError(f"Invalid or duplicate history row: {line}")
        steps.setdefault(step, {})[profile] = value
    for step, rows in steps.items():
        if rows.keys() != profiles:
            raise ValueError(f"Step {step} profile mismatch: {sorted(rows.keys() ^ profiles)}")
    return steps


def report(folder, budgets, path, record):
    profiles = budgets.keys() - {"x3-x4"}
    steps = history(path, profiles)
    now = {p: size(folder / p / "firmware.bin") for p in sorted(profiles)}
    if record is not None:
        if record in steps:
            if steps[record] != now:
                raise ValueError(f"Step {record} already recorded with different sizes")
        else:
            if record <= max(steps, default=0):
                raise ValueError("Only append a later step")
            steps[record] = now
            with path.open("a") as out:
                if not out.tell():
                    print(HEADER, file=out)
                for p, value in now.items():
                    print(record, p, value, sep="\t", file=out)
    elif not steps:
        raise ValueError("Use --record STEP to establish a baseline")
    start = min(steps)
    previous = max((s for s in steps if record is None or s < record), default=start)
    print(f"profile\tstep {previous}\t{record or 'now'}\tgrowth\tsince {start}\troom\tremaining")
    for profile, value in now.items():
        _, published, ceiling = budgets[profile]
        old = steps[previous][profile]
        total = value - steps[start][profile]
        room = ceiling - published
        print(profile, old, value, value - old, total, room, room - total, sep="\t")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    step = actions.add_parser("step", help="read PROFILE/firmware.bin for each development profile")
    step.add_argument("folder", type=Path)
    step.add_argument("--record", type=int, metavar="STEP")
    step.add_argument("--history", type=Path, default=HISTORY)
    check = actions.add_parser("release", help="check all files named in decision 5")
    check.add_argument("folder", type=Path)
    args = parser.parse_args()
    try:
        budgets = limits(DECISION)
        if args.action == "release":
            return release(args.folder, budgets)
        return report(args.folder, budgets, args.history, args.record)
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    sys.exit(main())
