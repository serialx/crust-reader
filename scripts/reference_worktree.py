#!/usr/bin/env python3
"""Make or remove a locked checkout of a parent or reference revision.

A cleanup of finished worktrees must skip locked ones. See gate.md.
"""
import argparse
from pathlib import Path
import subprocess
import sys

MARK = "reference: "


def git(*args, cwd=None):
    return subprocess.run(["git", *args], cwd=cwd, check=True, stdout=subprocess.PIPE, text=True).stdout


def lock_reason(path):
    """Return the lock reason of a linked worktree, or None if it has no lock."""
    for block in git("worktree", "list", "--porcelain", "-z").split("\0\0"):
        fields = dict(line.partition(" ")[::2] for line in block.split("\0"))
        if fields.get("worktree") and Path(fields["worktree"]).resolve() == path:
            return fields.get("locked")
    raise ValueError(f"not a worktree of this repository: {path}")


def add(path, revision, reason):
    # One command, so the checkout is never visible without its lock.
    git("worktree", "add", "--detach", "--lock", "--reason", MARK + reason, str(path), revision)


def remove(path):
    reason = lock_reason(path)
    if not (reason or "").startswith(MARK):
        raise ValueError(f"not made by this tool, lock reason {reason!r}: {path}")
    if changes := git("status", "--porcelain", cwd=path):
        raise ValueError(f"uncommitted files in {path}:\n{changes}")
    git("worktree", "unlock", str(path))
    try:
        # Git needs --force for a checkout with an initialized SDK submodule.
        git("worktree", "remove", "--force", str(path))
    except subprocess.CalledProcessError:
        if path.exists():
            git("worktree", "lock", "--reason", reason, str(path))
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("add", help="check out REVISION at PATH, detached and locked")
    command.add_argument("path", type=Path)
    command.add_argument("revision")
    command.add_argument("--reason", required=True, help="unit and purpose, for example 'GC10 parent image'")
    command = commands.add_parser("remove", help="unlock and remove a clean checkout made by add")
    command.add_argument("path", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "add":
            add(args.path.resolve(), args.revision, args.reason)
        else:
            remove(args.path.resolve())
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(exc, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
