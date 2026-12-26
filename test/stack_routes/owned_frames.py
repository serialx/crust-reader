"""Explain rising X3 stack bounds. Exit 1 for a thin rise owned by the unit or needing review.

Supply audit.py output directories to reuse the audit for each trusted revision.
Otherwise, run each revision's audit on the given ELF and its sibling map, in
a temporary source tree. The ownership pass always uses the local AUDIT2 reader.
Output is JSON. Each rise references the named entries in frames. A route
change with no growing symbol has its own review entry.
"""

import argparse
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys
import tempfile

import linked
import owned_inventory as inventory
import owned_routes

ROOT = Path(__file__).resolve().parents[2]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True)


def audit(rev, elf, directory, prefix):
    tree = directory / "tree"
    tree.mkdir(parents=True)
    archive = directory / "sources.tar"
    git("archive", "-o", archive, rev, "rust/crates", "lib", "src", "scripts", "test/stack_routes", "partitions.csv")
    subprocess.run(["tar", "-xf", archive, "-C", tree], check=True)
    (tree / "freeink-sdk").symlink_to(ROOT / "freeink-sdk")
    keys = tree / "lib/I18n/I18nKeys.h"
    if not keys.exists():
        keys.symlink_to(ROOT / "lib/I18n/I18nKeys.h")
    out = directory / "audit"
    run = subprocess.run([sys.executable, tree / "test/stack_routes/audit.py", "--elf", elf,
                          "--out", out, "--tool-prefix", prefix], cwd=tree, stdout=sys.stderr)
    # A budget violation is exactly when we need the explanation.
    if run.returncode:
        linked.require((out / "summary.json").exists() and linked.load_json(out / "summary.json")["failures"],
                       f"Audit did not finish for {rev}. Supply its completed audit directory.")
    return out


def sizes(rows):
    return {name: max(size or 0 for _, size in items) for name, items in rows.items()}


def rises(base, tip, old, new):
    """Compare every winning chain with its closest previous winner, including ties."""
    for label, (total, limit, chains) in tip.items():
        if label not in base or total <= base[label][0]:
            continue
        for chain in chains:
            prior, _, previous = base[label]
            counts = Counter(chain)
            closest = max(previous, key=lambda path: sum((counts & Counter(path)).values()))
            grew = sorted(name for name in counts if new.get(name, 0) > old.get(name, 0))
            extra = sorted(name for name in counts - Counter(closest) if name not in grew and new.get(name))
            # A different path, repeated frame or larger fixed charge can
            # increase a total even if every common symbol stayed flat.
            explained = sum(counts[name] * (new[name] - old.get(name, 0)) for name in grew)
            if extra or explained < total - prior:
                grew.append("[route or charge changed]")
            yield dict(route=label, before=prior, after=total, ceiling=limit, left=limit - total,
                       frames=grew, added=extra)


def verdict(row, frames):
    return row["left"] < 800 and any(frames[name]["verdict"] != "layout" for name in row["frames"])


def evidence(items, data):
    if not items:
        return None
    if len(items) == 1:
        pc = items[0][0]
        return dict(address=pc, **data[pc])
    return dict(issue="ambiguous symbol", files=sorted({path for pc, _ in items for path in data[pc]["files"]}))


def compare(base, tip, files, prefix):
    a, b = base[2], tip[2]
    old, new = sizes(a), sizes(b)
    changed = {key for key in old.keys() | new.keys() if old.get(key, 0) != new.get(key, 0)}
    common = owned_routes.stable_prefixes([base[1], tip[1]])
    before, after = [owned_routes.read(out, digest, common) for _, out, _, digest in (base, tip)]
    higher = list(rises(before.rows, after.rows, old, new))
    for row in higher:
        site = "/".join(row["route"].split("/")[:5])
        if site in before.sites:
            row.update(base_row=before.sites[site], tip_row=after.sites[site])
    before, after = before.rows, after.rows
    unmatched = sorted(after.keys() - before.keys())
    counts = dict(base=len(before), tip=len(after), new=len(unmatched), removed=len(before.keys() - after.keys()))
    del before, after
    left, right = [inventory.inventories(elf, out, prefix, rows, changed) for elf, out, rows, _ in (base, tip)]
    frames = {}
    for name in sorted(changed):
        x = evidence(a.get(name), left)
        y = evidence(b.get(name), right)
        result, reason = inventory.classify(x, y, files)
        frames[name] = dict(before=old.get(name, 0), after=new.get(name, 0), verdict=result, reason=reason,
                            base=x, tip=y)
    if any(row["added"] or "[route or charge changed]" in row["frames"] for row in higher):
        frames["[route or charge changed]"] = dict(verdict="review", reason="path or charge needs separate proof")
    failures = sum(verdict(row, frames) for row in higher)
    return dict(counts=counts, unmatched=unmatched, frames=frames, rises=higher, failures=failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("base", "tip"):
        parser.add_argument("--" + key, required=True, help="trusted Git revision")
        parser.add_argument("--" + key + "-elf", type=Path, required=True)
        parser.add_argument("--audit-" + key, type=Path)
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    opts = parser.parse_args()
    try:
        linked.check_tools(opts.tool_prefix)
        revs = [git("rev-parse", "--verify", "--end-of-options", rev + "^{commit}").strip()
                for rev in (opts.base, opts.tip)]
        files = set(git("diff", "--name-only", "--no-renames", "-z", *revs).strip("\0").split("\0")) - {""}
        with tempfile.TemporaryDirectory(prefix="owned-frames-") as tmp:
            pair = []
            for key, rev in zip(("base", "tip"), revs):
                elf = getattr(opts, key + "_elf").resolve()
                digest = linked.digest(elf)
                out = getattr(opts, "audit_" + key) or audit(rev, elf, Path(tmp) / key, opts.tool_prefix)
                pair.append((elf, out, inventory.frames(out, digest), digest))
            report = compare(*pair, files, opts.tool_prefix)
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    report.update(revisions=revs, elfs=[item[-1] for item in pair], files=sorted(files))
    json.dump(report, sys.stdout, indent=2)
    print()
    return int(bool(report["failures"]))


if __name__ == "__main__":
    sys.exit(main())
