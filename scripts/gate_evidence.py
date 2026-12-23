"""Read the reports produced by the existing build, stack and screen tools."""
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


def samples(root, run):
    from capture import activity_at, records

    directory = root / run["artifact_dir"] / "run"
    console = records(directory / "console.jsonl")
    markers = records(directory / "run.jsonl")
    ends = {m["name"]: m["t"] for m in markers if m.get("step") == "mark"}
    rows = {}
    for screen in run["screens"]:
        name = screen["id"]
        start, stop = ends["before-" + name], ends["after-" + name]
        rows[name] = {}
        for entry in console:
            if not start <= entry["t"] <= stop:
                continue
            match = MEMORY.search(entry["line"])
            if match and activity_at(console, entry["t"]) == screen["activity_expected"]:
                bank = "psram" if match[1] else "internal"
                rows[name][bank] = dict(free=int(match[2]), minimum=int(match[3]), largest=int(match[4]))
    return rows


def heap_pairs(before, after, groups):
    sys.path.insert(0, str(UI.resolve()))
    old = {r["name"]: r for r in read(before / "manifest.json")["runs"]}
    pairs = {}
    for run in read(after / "manifest.json")["runs"]:
        if groups and run["group"] not in groups:
            continue
        name = run["name"]
        left, right = samples(before, old[name]), samples(after, run)
        if left.keys() != right.keys():
            raise ValueError(f"Screen set mismatch: {name}")
        for screen in right:
            pairs[f"{name}/{screen}"] = {"before": left[screen], "after": right[screen]}
    return pairs


if __name__ == "__main__":
    print(json.dumps(heap_pairs(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]), indent=2))
