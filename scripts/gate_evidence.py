"""Read the reports produced by the existing build, stack and screen tools."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys

UI = Path("test/ui_screens")
ARTIFACTS = ("firmware.bin", "firmware.elf", "partitions.bin", "bootloader.bin")


def read(path):
    return json.loads(path.read_bytes())


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def stats(root):
    data = read(root / "firmware-stats.json")
    metrics = {name: data[name] for name in ("image", "ram", "flash")}
    if data["environment"] != "default" or not all(isinstance(v, int) and v > 0 for v in metrics.values()):
        raise ValueError("Incomplete default firmware measurements")
    return metrics


def differences(before, after):
    return {key: [before.get(key), after.get(key)] for key in sorted(before.keys() | after.keys())
            if before.get(key) != after.get(key)}


def stack_totals(root):
    work = root / "stack-audit"
    chains = read(work / "stack/candidate/default/selected-production-chains.json")
    continuations = read(work / "sleep-continuations.json")
    summary = read(work / "summary.json")
    if summary["failures"]:
        raise ValueError("Stack audit failed")
    if chains["elf_sha256"] != summary["elf"] or continuations["elf"] != summary["elf"]:
        raise ValueError("Stack reports are for different ELFs")
    routes = chains["routes"]
    sleep = continuations["rows"]
    totals = {name: row["total"] for name, row in routes.items()}
    totals.update({f"{name}/{kind}": row["total"] for name, kinds in sleep.items()
                   for kind, row in kinds.items()})
    return totals


# src/main.cpp memory_diagnostic emits periodic samples, not a sample for every shot.
MEMORY = re.compile(r"\[MEM\] (PSRAM: )?Free: (\d+) bytes, Total: \d+ bytes, "
                    r"Min Free: (\d+) bytes, MaxAlloc: (\d+) bytes")


def occurrences(names):
    counts = Counter()
    for name in names:
        counts[name] += 1
        yield name, counts[name]


def check_order(case, plan, names, side):
    """Compare occurrence keys before building any dictionary of measurements."""
    if plan == names:
        return
    expected = list(occurrences(plan))
    actual = list(occurrences(names))
    for mark, number in actual:
        if (mark, number) not in expected:
            raise ValueError(f"{case}: extra {mark} #{number} on {side}")
    for mark, number in expected:
        if (mark, number) not in actual:
            raise ValueError(f"{case}: missing {mark} #{number} on {side}")
    for key, (mark, number) in zip(expected, actual):
        if key != (mark, number):
            raise ValueError(f"{case}: out of order {mark} #{number} on {side}")


def pair_marks(case, plan, before, after):
    """Each planned event needs all its banks on both sides. Deltas are evidence only."""
    for side, rows in (("before", before), ("after", after)):
        check_order(case, plan, [name for name, _ in rows], side)
    pairs = {}
    for (mark, number), (_, left), (_, right) in zip(occurrences(plan), before, after, strict=True):
        for side, banks, other in (("before", left, right), ("after", right, left)):
            missing = sorted(other.keys() - banks.keys())
            if not banks or missing:
                what = ", ".join(missing) or "sample"
                raise ValueError(f"{case}: {mark} #{number} missing {what} on {side}")
        delta = {bank: {field: right[bank][field] - left[bank][field]
                        for field in ("free", "minimum", "largest")} for bank in left}
        pairs[mark, number] = dict(before=left, after=right, delta=delta)
    return pairs


def heap_steps(run):
    steps = run.get("contract", {}).get("steps", [])
    return [step[5:] for step in steps if step.startswith("heap:")]


def planned_marks(run):
    marks = heap_steps(run)
    if run.get("no_heap_marks") is True:
        if marks:
            raise ValueError(f"{run['name']}: no_heap_marks conflicts with {marks[0]} #1")
        return []
    # Ordinary gate captures have screen intervals but no explicit heap steps.
    plan = marks or [screen["id"] for screen in run["screens"]]
    if not plan or not all(plan):
        raise ValueError(f"{run['name']}: no mark plan or explicit no_heap_marks entry")
    return plan


def samples(root, run, side):
    from capture import activity_at, records

    case = run["name"]
    directory = root / run["artifact_dir"] / "run"
    events = records(directory / "run.jsonl")
    marks = [e for e in events if e.get("step") == "heap"]
    planned = heap_steps(run)
    if marks and not planned:
        raise ValueError(f"{case}: extra {marks[0]['name']} #1 on {side}")
    if planned or run.get("no_heap_marks") is True:
        rows = []
        for event, (name, number) in zip(marks, occurrences(e["name"] for e in marks), strict=True):
            if event.get("ok") is False or any(h["corrupt"] for h in event.get("heaps", [])):
                raise ValueError(f"{case}: failed or corrupt {name} #{number} on {side}")
            if any(type(event.get(k)) is not int for k in ("free", "min_free", "largest")):
                raise ValueError(f"{case}: incomplete {name} #{number} on {side}")
            sample = dict(free=event["free"], minimum=event["min_free"], largest=event["largest"])
            rows.append((name, {"internal": sample}))
        return rows

    console = records(directory / "console.jsonl")
    bounds = [m for m in events if m.get("step") == "mark" and m["name"].startswith(("before-", "after-"))]
    expected = [prefix + s["id"] for s in run["screens"] for prefix in ("before-", "after-")]
    check_order(case, expected, [m["name"] for m in bounds], side)
    rows = []
    for screen, begin, end in zip(run["screens"], bounds[::2], bounds[1::2], strict=True):
        # One mark per interval. Keep the last periodic diagnostic per bank (gate.md).
        banks = {}
        for entry in console:
            if not begin["t"] <= entry["t"] <= end["t"]:
                continue
            match = MEMORY.search(entry["line"])
            if match and activity_at(console, entry["t"]) == screen["activity_expected"]:
                bank = "psram" if match[1] else "internal"
                banks[bank] = dict(free=int(match[2]), minimum=int(match[3]), largest=int(match[4]))
        rows.append((screen["id"], banks))
    return rows


def selected_runs(root, groups, side):
    runs = {}
    for run in read(root / "manifest.json")["runs"]:
        if groups and run["group"] not in groups:
            continue
        case = run["name"]
        if case in runs:
            mark = (planned_marks(run) or ["no_heap_marks"])[0]
            raise ValueError(f"{case}: duplicate case on {side} at {mark} #1")
        runs[case] = run
    return runs


def heap_pairs(before, after, groups):
    if str(UI.resolve()) not in sys.path:
        sys.path.insert(0, str(UI.resolve()))
    old = selected_runs(before, groups, "before")
    new = selected_runs(after, groups, "after")
    if not old and not new:
        raise ValueError("No selected heap cases")
    pairs = {}
    for case in sorted(old.keys() | new.keys()):
        plan = planned_marks(old.get(case) or new[case])
        if case not in old or case not in new:
            side = "before" if case not in old else "after"
            mark = plan[0] if plan else "no_heap_marks"
            raise ValueError(f"{case}: missing {mark} #1 on {side} (case absent)")
        check_order(case, plan, planned_marks(new[case]), "after plan")
        if heap_steps(old[case]) != heap_steps(new[case]):
            raise ValueError(f"{case}: changed source for {plan[0]} #1")
        left = samples(before, old[case], "before")
        right = samples(after, new[case], "after")
        rows = pair_marks(case, plan, left, right)
        if not plan:
            if case in pairs:
                raise ValueError(f"{case}: duplicate output key for no_heap_marks")
            pairs[case] = dict(no_heap_marks=True)
        for (mark, number), row in rows.items():
            # Preserve the old paths for the first occurrence.
            key = f"{case}/{mark}" + (f" #{number}" if number > 1 else "")
            if key in pairs:
                raise ValueError(f"{case}: duplicate output key for {mark} #{number}")
            pairs[key] = row
    return pairs


if __name__ == "__main__":
    try:
        print(json.dumps(heap_pairs(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]), indent=2))
    except (ValueError, KeyError, OSError) as exc:
        sys.exit(str(exc))
