"""Read the reports produced by the existing build, stack and screen tools."""
import hashlib
import json
from pathlib import Path
import re
import sys

UI = Path("test/ui_screens")
ARTIFACTS = ("firmware.bin", "firmware.elf", "partitions.bin", "bootloader.bin")
HARNESS = ("capture.py", "contracts.py", "fixtures.py", "fault.py", "screens.json")
REPORTS = ("pio.log", "firmware-stats.json", "check.log", "stack-audit/summary.json",
           "stack-audit/stack/candidate/default/selected-production-chains.json",
           "stack-audit/sleep-continuations.json", "before/manifest.json")


def read(path):
    return json.loads(path.read_bytes())


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def harness():
    return {name: digest(UI / name) for name in HARNESS}


def bundle_path(store, revision):
    key = hashlib.sha256(json.dumps(harness(), sort_keys=True).encode()).hexdigest()
    return store / revision / key


def stats(root):
    data = read(root / "firmware-stats.json")
    metrics = {name: data[name] for name in ("image", "ram", "flash")}
    if data["environment"] != "default" or not all(isinstance(v, int) and v > 0 for v in metrics.values()):
        raise ValueError("Incomplete default firmware measurements")
    return metrics


def check_bundle(root, revision):
    if not root.is_dir():
        raise ValueError(f"No baseline matching revision {revision} and harness hash {root.name}")
    manifest = read(root / "before/manifest.json")
    if manifest["harness_sha256"] != harness():
        raise ValueError("Baseline harness hash mismatch")
    if manifest["status"] != "passed" or not manifest["runs"]:
        raise ValueError("Incomplete baseline capture")
    if read(root / "firmware-stats.json")["sha"] != revision:
        raise ValueError("Baseline revision mismatch")
    stats(root)
    audit = read(root / "stack-audit/summary.json")
    if audit["failures"]:
        raise ValueError("Baseline stack audit failed")
    stack_totals(root)
    for name in ARTIFACTS:
        if manifest["artifacts"][name] != digest(root / "capture-build" / name):
            raise ValueError(f"Baseline firmware hash mismatch: {name}")
    return {name: digest(root / name) for name in REPORTS}


def differences(before, after):
    return {key: [before.get(key), after.get(key)] for key in sorted(before.keys() | after.keys())
            if before.get(key) != after.get(key)}


def stack_totals(root):
    work = root / "stack-audit"
    chains = read(work / "stack/candidate/default/selected-production-chains.json")
    continuations = read(work / "sleep-continuations.json")
    summary = read(work / "summary.json")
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
