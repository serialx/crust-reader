#!/usr/bin/env python3
"""Compare completed audits of the same kind. See README.md for the reporting line."""
import argparse
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
import sys

import owned_routes
import replay


def load(path):
    return json.loads(path.read_bytes())


def kind(folder):
    if (folder / "stack-gh-release/release/physical.tsv").is_file():
        return "release"
    return load(folder / "summary.json").get("mode", "default")


def release(folder):
    directory = folder / "stack-gh-release/release"
    rows = {}
    with (directory / "physical.tsv").open() as source:
        for row in csv.DictReader(source, delimiter="\t"):
            key = row["task"] + "/" + row["key"]
            if key in rows:
                raise ValueError(f"Duplicate physical key {key}")
            rows[key] = int(row["bound"]), int(row["ceiling"])
    if not rows or len(rows) != load(directory / "coverage.json")["rows"]:
        raise ValueError(f"Incomplete release table in {folder}")
    peaks = {task: max(bound for k, (bound, _) in rows.items() if k.startswith(task + "/"))
             for task in ("loop", "render")}
    return rows, peaks


def comparison(folder):
    summary = load(folder / "summary.json")
    screen = load(folder / "simple-screen-stack.json")
    sleep = load(folder / "sleep-continuations.json")
    selected = load(folder / owned_routes.WORK / "selected-production-chains.json")
    if not screen["elf"] == sleep["elf"] == summary["elf"] == selected["elf_sha256"]:
        raise ValueError(f"Mixed comparison ELFs in {folder}")
    rows = {}
    baseline = load(owned_routes.DATA / "totals.json")["routes"]
    for name, row in selected["routes"].items():
        # allowance counts frames, not bytes. Use the ordinary task ceilings
        # and the same inherited QR exception as owned_routes.read.
        limit = replay.LIMITS.get(row["task"])
        if limit is None:
            if row["task"] != "excluded-render" or name != "owned-qr-encoder-INHERITED-EXCEPTION":
                raise ValueError(f"Unknown task for {name}")
            limit = baseline[name] + 16
        rows["ordinary/" + name] = row["total"], limit
    for name, continuations in sleep["rows"].items():
        for end, row in continuations.items():
            rows["sleep/" + name + "/" + end] = row["total"], row["total"] + row["margin"]
    themes = screen["settings_theme_guard"]["routes"]
    for label, routes in (("screen", screen["routes"]), ("theme", themes)):
        for name, row in routes.items():
            rows[label + "/" + name] = row["total"], row["total"] + row["margin"]
    expected = summary["routes"] + summary["continuations"] + summary["screen_routes"] + len(themes)
    if not rows or len(rows) != expected:
        raise ValueError(f"Incomplete comparison in {folder}")
    return rows, {task: summary["maxima"][task][0] for task in ("loop", "render")}


def default(folder, pairing, *, prior=False):
    digest = load(folder / "summary.json")["elf"]
    # Drop the charged chains before reading the next audit. Keep the same
    # replay occurrence numbers on both sides even when a call was inlined.
    bounds = owned_routes.read(folder, digest, pairing, prior=prior)
    rows = {k: v[:2] for k, v in bounds.rows.items()}
    selected = load(folder / owned_routes.WORK / "selected-production-chains.json")["routes"]
    peaks = {}
    for task in ("loop", "render"):
        peaks["ordinary/" + task] = max(row["total"] for row in selected.values() if row["task"] == task)
        for mode in ("stack", "resident"):
            prefix = f"{mode}/maximum/{task}/"
            peaks[mode + "/" + task] = max(value for k, (value, _) in rows.items() if k.startswith(prefix))
    return (rows, peaks), bounds.site_details


def family(key):
    head, sep, tail = key.partition("sleep/")
    if sep:
        return head + "sleep/" + tail.split("/")[0]
    return "/".join(key.split("/")[:2])


def read_exceptions(path):
    reasons = {}
    if path:
        for line in path.read_text().splitlines():
            if not line.strip() or line.startswith("#"):
                continue
            key, _, reason = line.partition("\t")
            if not key or not reason.strip() or key in reasons:
                raise ValueError(f"{path}: expected unique KEY<TAB>REASON, got {line!r}")
            reasons[key] = reason.strip()
    return reasons


def report_sites(side, keys, rows, details, partners, spare, explanations):
    """Group diagnostics by raw row, keeping both modes and every target check."""
    groups = defaultdict(lambda: defaultdict(list))
    callbacks = Counter()
    reported = set()
    for key in keys:
        parts = key.split("/", 5)
        site = "/".join(parts[:5])
        if site not in details:
            continue
        if site in partners:
            # Only a callback differs. Keep the individual new-below report.
            if side == "before":
                callbacks[parts[0], parts[2], parts[5], bool(explanations[key])] += 1
                reported.add(key)
            continue
        groups[details[site]][parts[0]].append(key)

    for (mode, task, target, explained), count in sorted(callbacks.items()):
        reason = "explained" if explained else "unexplained"
        print(f"removed callback {mode}/{task}/{target}: {count} sites, {reason}")
    for (index, task, pc, prefix), modes in sorted(groups.items()):
        print(f"{side} only: {task} row {index}, PC {pc or '-'}, prefix ends: {' -> '.join(prefix) or '-'}")
        for mode, targets in sorted(modes.items()):
            reported.update(targets)
            largest = max(rows[key][0] for key in targets)
            if side == "before":
                count = sum(not explanations[key] for key in targets)
                note = f"{count} unexplained"
            else:
                tight = [key.split("/", 5)[5] for key in targets if rows[key][1] - rows[key][0] < spare]
                note = f"below {spare} B: {', '.join(sorted(tight)) or '-'}"
            print(f"  {mode}: {len(targets)} targets, largest bound {largest} B, {note}")
    return reported


def compare(before, after, spare, removed, accepted, sites=None):
    old, peaks = before
    new, current = after
    lost = old.keys() - new.keys()
    added = new.keys() - old.keys()
    both = old.keys() & new.keys()
    print(f"keys {len(old)} -> {len(new)}, common {len(both)}, added {len(added)}, removed {len(lost)}")
    for name in peaks:
        print(f"maximum {name}: {peaks[name]} -> {current[name]}")
    for label, keys in (("added", added), ("removed", lost)):
        for group, count in sorted(Counter(map(family, keys)).items()):
            print(f"{label} family {group}: {count}")

    # Match exact components for every lost key, even in a grouped report.
    explanations = {key: removed.intersection(key.split("/")) for key in lost}
    lost_sites = added_sites = set()
    if sites is not None:
        lost_sites = report_sites("before", lost, old, sites[0], sites[1], spare, explanations)
        added_sites = report_sites("after", added, new, sites[1], sites[0], spare, None)
    failed = not all(explanations.values())
    for key in sorted(lost - lost_sites):
        print("removed", key, ", ".join(sorted(explanations[key])) or "unexplained", sep="\t")

    changed = sorted(key for key in both if old[key] != new[key])
    deltas = Counter(new[k][0] - old[k][0] for k in changed if old[k][0] != new[k][0])
    for delta, count in sorted(deltas.items()):
        print(f"bound {delta:+d} B: {count}")
    ceilings = [k for k in changed if old[k][1] != new[k][1]]
    print(f"changed ceilings {len(ceilings)}")
    for key in ceilings:
        print("ceiling", key, old[key][1], new[key][1], sep="\t")
    tight = [sum(limit - bound < spare for bound, limit in rows.values()) for rows in (old, new)]
    print(f"below {spare} B: {tight[0]} -> {tight[1]}")
    for key in sorted(added - added_sites):
        value, limit = new[key]
        if limit - value < spare:
            print("new below", key, value, limit, limit - value, sep="\t")
    for key in changed:
        value, limit = new[key]
        prior, cap = old[key]
        if min(limit - value, cap - prior) >= spare:
            continue
        label = "below" if limit - value < spare else "left below"
        if cap - prior >= spare:
            if key in accepted:
                label = "accepted crossing: " + accepted[key]
            else:
                label = "crossed"
                failed = True
        print(label, key, prior, value, limit, limit - value, sep="\t")
    if not (added or lost or changed or peaks != current):
        print("no difference")
    return int(failed or bool(ceilings))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--spare", type=int, default=256, help="reporting line in bytes (default 256)")
    parser.add_argument("--removed-functions", type=Path, help="one removed function per line, exact key component")
    parser.add_argument("--accept-crossings", type=Path, help="one exact KEY<TAB>REASON per line")
    args = parser.parse_args()
    if args.spare < 0:
        parser.error("--spare must be nonnegative")
    try:
        removed = set()
        if args.removed_functions:
            removed = {s.strip() for s in args.removed_functions.read_text().splitlines()
                       if s.strip() and not s.startswith("#")}
        accepted = read_exceptions(args.accept_crossings)
        mode = kind(args.before)
        if mode != kind(args.after) or mode not in ("default", "release", "compare"):
            raise ValueError("Expected two audits of the same kind")
        folders = args.before, args.after
        sites = None
        if mode == "default":
            pairing = owned_routes.stable_prefixes(folders)
            before, left = default(args.before, pairing, prior=True)
            after, right = default(args.after, pairing)
            sites = left, right
        else:
            before, after = map(release if mode == "release" else comparison, folders)
        return compare(before, after, args.spare, removed, accepted, sites)
    except (KeyError, TypeError, OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    sys.exit(main())
