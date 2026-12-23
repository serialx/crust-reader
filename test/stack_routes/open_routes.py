"""Stored replay routes above a stack limit that wait for a maintainer decision.

data/open-routes.json lists them. A listed route is not a ceiling: the audit
still exits 1 while one remains. Any other route above a limit, and a listed
route that grows by one byte, exits 2 and is named as unexpected. The list covers
the measurement with all conditions. A failure in memory is always unexpected.

Usage after an audit: python3 open_routes.py AUDIT_OUT --write
"""

import argparse
import hashlib
import json
from pathlib import Path

import budgets

LIST = Path(__file__).parent / "data/open-routes.json"
EXPECTED, UNEXPECTED = 1, 2


def key(row):
    # The program counter moves with every build. The ordered prefix does not.
    chain = "\n".join([row["task"], *row["prefix"]])
    return hashlib.sha256(chain.encode()).hexdigest()


def over(row, limits):
    """Failing exports of one route. A broken named ceiling keeps its own name."""
    start = "replay/" + row["task"] + "/"
    return {name.removeprefix(start): total for name, total, _ in budgets.replay_budgets([row], limits)[1]}


def measure(routes, limits):
    found = {}
    for row in routes:
        failing = over(row, limits)
        if failing:
            entry = found.setdefault(key(row), dict(task=row["task"], end=row["prefix"][-1], targets={}))
            for target, total in failing.items():
                entry["targets"][target] = max(entry["targets"].get(target, 0), total)
    return found


def load(path=LIST):
    return json.loads(path.read_text())


def listed(row, limits, pinned):
    """Whether the deepest continuation of this route is one listed failure."""
    failing = over(row, limits)
    known = pinned.get(key(row), {}).get("targets", {})
    return bool(failing) and max(failing.values()) == row["total"] and all(
        total <= known.get(target, 0) for target, total in failing.items())


def compare(pinned, found):
    """Return unexpected growth or additions, then listed values that improved."""
    worse, better = [], []
    for route in sorted(pinned.keys() | found.keys()):
        before = pinned.get(route, {}).get("targets", {})
        after = found.get(route, {}).get("targets", {})
        entry = found.get(route) or pinned[route]
        for target in sorted(before.keys() | after.keys()):
            old, new = before.get(target), after.get(target)
            row = (entry["task"], target, entry["end"], old, new)
            if new is not None and (old is None or new > old):
                worse.append(row)
            elif new != old:
                better.append(row)
    return worse, better


def verdict(failures, routes, limits, pinned):
    """Exit code and report lines for the failures left after every named gate."""
    found = measure(routes, limits)
    worse, better = compare(pinned, found)
    # A group is covered only by its listed rows, at exactly the measured peak.
    peaks = {}
    for entry in found.values():
        for target, total in entry["targets"].items():
            name = "replay/" + entry["task"] + "/" + target
            peaks[name] = max(peaks.get(name, 0), total)
    other = [f for f in failures if peaks.get(f[0]) != f[1]]
    lines = [f"UNEXPECTED {task}/{target} {old or 'not listed'} -> {new} B after {end}"
             for task, target, end, old, new in worse]
    lines += [f"UNEXPECTED {failure}" for failure in other]
    lines += [f"improved {task}/{target} {old} -> {new or 'within the limit or gone'} after {end}: renew open-routes.json"
              for task, target, end, old, new in better]
    if worse or other:
        return UNEXPECTED, lines
    if failures:
        count = sum(len(entry["targets"]) for entry in found.values())
        lines.append(f"OPEN: only the {len(found)} listed routes ({count} exports) are above a limit")
        return EXPECTED, lines
    return 0, lines


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("out", type=Path)
    args.add_argument("--write", action="store_true")
    options = args.parse_args()
    rows = measure(json.loads((options.out / "replay-stack.json").read_text())["routes"], budgets.ALL)
    text = json.dumps(dict(sorted(rows.items())), indent=1, sort_keys=True) + "\n"
    if options.write:
        LIST.write_text(text)
    else:
        print(text, end="")
