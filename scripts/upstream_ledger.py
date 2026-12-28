#!/usr/bin/env python3
"""Check an upstream Git range against the Markdown ledger and group its rows."""
import argparse
from pathlib import Path
import re
import subprocess
import sys


LEDGER = Path(__file__).resolve().parents[1] / "docs/contributing/upstream/after-2.1.0.md"
STATES = ("taken", "not needed", "planned", "needs decision")


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], check=True,
                          capture_output=True, text=True).stdout.strip()


def check(repo, revision_range, ledger):
    commits = set(git(repo, "rev-list", "--end-of-options", revision_range, "--").splitlines())
    remaining = commits.copy()
    groups = {state: [] for state in STATES}
    errors = []
    header = None
    for number, line in enumerate(ledger.read_text(encoding="utf-8").splitlines(), 1):
        line = line.strip()
        if not line.startswith("|"):
            continue
        fields = [cell.strip() for cell in line.strip("|").split("|")]
        if fields[0] == "Commit" and "State" in fields:
            header = fields
            continue
        if all(re.fullmatch(r":?-+:?", cell) for cell in fields):
            continue
        where = f"{ledger}:{number}"
        if not header or len(fields) != len(header):
            errors.append(f"{where}: malformed ledger row")
            continue
        short = fields[0]
        state = fields[header.index("State")]
        if state not in groups:
            errors.append(f"{where}: unknown state {state!r}")
        if not re.fullmatch(r"[0-9a-f]{7,64}", short):
            errors.append(f"{where}: invalid commit {short!r}")
            continue
        try:
            commit = git(repo, "rev-parse", "--verify", short + "^{commit}")
        except subprocess.CalledProcessError:
            errors.append(f"{where}: unknown or ambiguous commit {short}")
            continue
        if commit not in commits:
            errors.append(f"{where}: {short} outside range")
        elif commit not in remaining:
            errors.append(f"{where}: duplicate row for {short}")
        else:
            remaining.remove(commit)
            if state in groups:
                groups[state].append(line)
    if not header:
        errors.append(f"{ledger}: missing Commit and State header")
    errors.extend(f"missing row for {commit}" for commit in sorted(remaining))
    if errors:
        raise ValueError("\n".join(errors))
    return groups


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("revision_range", help="for example 2.1.0..82bb8a3c")
    parser.add_argument("--ledger", type=Path, default=LEDGER)
    args = parser.parse_args()
    try:
        groups = check(args.repo, args.revision_range, args.ledger)
    except subprocess.CalledProcessError as error:
        print(error.stderr.strip(), file=sys.stderr)
        return 1
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    for state, rows in groups.items():
        print(f"{state} ({len(rows)})")
        for row in rows:
            print(row)
    return 0


if __name__ == "__main__":
    sys.exit(main())
