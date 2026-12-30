"""Score retained X3 runs. Usage: python3 compare.py RECORDINGS > score.json.

The raw observer records sampled ADC/GPIO edges (A/K), BUSY (B), SPI
groups (P/S), and optional cumulative symbol charges/entries (W).
Counts include the whole translation block on entry. Never rank by them.
"""

import argparse
import hashlib
import itertools
import json
import re
from pathlib import Path
from statistics import mean

WINDOWS = Path(__file__).with_name("windows.json")
KEYS = {(1, 3597): "back", (1, 2694): "confirm", (1, 5): "right",
        (2, 2242): "up", (2, 5): "down", (3, 0): "power"}
MEM = re.compile(r"\[MEM\] Free: (\d+) bytes, .*MaxAlloc: (\d+) bytes")
REFUSAL = re.compile(
    r"left out|omit(?:ted|ting)|missing (?:picture|image)|(?:picture|image).*skipp"
    r"|out of memory|\boom\b|not enough (?:memory|heap)|no memory|ESP_ERR_NO_MEM"
    r"|(?:fail|refus|denied).*alloc|alloc.*(?:fail|refus|denied)|memory error", re.I)
CLIP = re.compile(r"Outside range \((\d+), (\d+)\)")
RUNS = {"cp": "cp", "repeat-cp": "cp", "crust": "crust",
        "symbol-crust": "crust", "symbol-local": "local"}


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def read_spy(path):
    samples, busy, panel, card, counters = [], [], [], [], {}
    clocks = [(0, 0)]
    for line in path.read_text().splitlines():
        kind, *v = line.split()
        if kind == "C":
            clocks.append((int(v[0]), int(v[1])))
        elif kind == "W":
            counters[int(v[0])] = [tuple(map(int, pair.split("/"))) for pair in v[1:]]
        elif kind == "A":
            samples.append(tuple(map(int, v)))
        elif kind == "K":
            samples.append((int(v[0]), int(v[1]), 3, int(v[2])))
        elif kind == "B":
            busy.append(tuple(map(int, v)))
        elif kind in ("S", "P"):
            # First/last guest ns, D/C, bytes, up to eight leading bytes.
            row = (int(v[0]), int(v[1]), int(v[6]), int(v[8]), bytes.fromhex(v[10]))
            (panel if kind == "P" else card).append(row)
    return samples, busy, panel, card, counters, clocks


def edges(samples, start, stop, key, hold):
    # X3 ADC idle is 4095. Power is active low. The release is a
    # firmware sample, which can be late during a blocking display call.
    active = None
    changes = []
    for ns, raw, channel, value in samples:
        if not start <= ns < stop:
            continue
        if value == (1 if channel == 3 else 4095):
            if channel == active:
                changes.append((ns, raw))
                active = None
            continue
        check(KEYS.get((channel, value)) == key, "wrong sampled key")
        if active is None:
            changes.append((ns, raw))
            active = channel
    check(len(changes) == 2 and active is None, "missing or extra input edge")
    elapsed = (changes[1][0] - changes[0][0]) / 1e6
    check(elapsed >= hold - 30 and (key == "power" or elapsed <= hold + 30),
          "misaligned press or release")
    return changes


def timeline(steps, samples):
    marks = [i for i, s in enumerate(steps) if s["step"] == "mark"]
    windows = {}
    first = steps[marks[0]]
    # Reset is time zero. Power is already held when firmware first polls it.
    boot = edges(samples, 0, first["guest_ms"] * 10**6, "power", 500)
    windows["home"] = (0, first, [(0, 0), *boot], None)
    for i, j in zip(marks, marks[1:]):
        left, right = steps[i], steps[j]
        press, = [s for s in steps[i:j] if s["step"] == "press"]
        _, key, hold = press["text"].split(":")
        check((press["key"], press["hold_ms"]) == (key, int(hold)), "input edge metadata")
        pair = edges(samples, left["guest_ms"] * 10**6, right["guest_ms"] * 10**6,
                     key, int(hold))
        windows[left["name"]] = (left["t"], right, pair, left)
    return windows


def counts(counters, start, end, names):
    if not counters:
        return None
    initial = counters[start] if start else [(0, 0)] * len(names)
    diff = {name: [b - a, n - m] for name, (a, m), (b, n) in
            zip(names, initial, counters[end], strict=True)}
    removed = sum(diff[k][0] for k in names[:15])
    check(0 <= removed <= end - start, "invalid wait counts")
    return dict(without_waits=end - start - removed, wait_instructions=removed,
                instructions_and_entries=diff)


def memory(console, start, stop):
    # Restrict the log to one action. Discard samples before the last draw.
    result = None
    for event in console:
        if start <= event["t"] < stop:
            if "Wait complete:" in event["line"]:
                result = None
            match = MEM.search(event["line"])
            if match:
                result = dict(free=int(match[1]), largest=int(match[2]), line=event["line"])
                for key, label in (("total", "Total"), ("minimum", "Min Free")):
                    value = re.search(label + r": (\d+) bytes", event["line"])
                    if value:
                        result[key] = int(value[1])
    return result


def check_logs(log, console):
    issues = set()
    for line in [*log.splitlines(), *(e["line"] for e in console)]:
        if REFUSAL.search(line):
            issues.add(line)
        if "Outside range" in line:
            # The 480x800 fixture extends eight rows past this X3 panel.
            match = CLIP.search(line)
            if not match or (int(match[1]) < 528 and int(match[2]) < 792):
                issues.add("unexplained clipping: " + line)
    return sorted(issues)


def measure(window, trace, console, names):
    host_start, stop, changes, mark = window
    (_, busy, panel, card, counters, clocks) = trace
    start, raw = changes[0]
    limit = stop["guest_ms"] * 10**6
    # Close on BUSY high for the last display refresh, excluding power-down
    # and any post-refresh mirror transfer. X3 command 0x12 starts a refresh.
    commands = [a for a, _, dc, _, data in panel
                if start <= a < limit and dc == 0 and data == b"\x12"]
    number = stop["panel_refreshes"] - (mark or {}).get("panel_refreshes", 0)
    check(number == len(commands) and number, "refresh counters disagree")
    transitions = [event for event in busy if commands[-1] <= event[0] < limit]
    check([event[3] for event in transitions[:2]] == [0, 1], "missing BUSY cycle")
    end, cpu_end, last, _ = transitions[1]
    # A/K do not contain the busy clock. Bound it with adjacent C records.
    before = max(cpu for t, cpu in clocks if t <= start)
    after = min(cpu for t, cpu in clocks if t >= start)
    check(before <= after <= cpu_end, "invalid CPU clock samples")
    wire = [p for p in panel if start <= p[0] <= end]
    sd = [s for s in card if start <= s[0] <= end]
    # GOALS1 sdrep.py counts CMD17/CMD18 starts visible in the group prefix.
    # One multi-block command can read many sectors.
    reads = sum(bool(re.search(b"^[\\xff]*[QR].{5}", s[4], re.S)) for s in sd)
    check(end > start and last > raw, "invalid measurement interval")
    return dict(edges_ns=[p[0] for p in changes], end_ns=end, raw=last - raw,
                symbols=counts(counters, raw, last, names), wall_ms=(end - start) / 1e6,
                cpu_busy_ms=[(cpu_end - after) / 1e6, (cpu_end - before) / 1e6],
                panel_busy_ms=round(stop["panel_refresh_ms"] - (mark or {}).get("panel_refresh_ms", 0), 3),
                busy_edges=sum(start <= t <= end for t, *_ in busy),
                refreshes=number, panel_bytes=sum(p[3] for p in wire),
                settled_panel_bytes=sum(p[3] for p in panel if start <= p[0] < limit),
                sd_read_commands=reads, sd_spi_bytes=sum(s[3] for s in sd),
                memory=memory(console, host_start, stop["t"]))


def schedule(case, repeat):
    steps = case["steps"]
    if repeat > 2 and "cold" in case["actions"]:
        return dict(case, steps=steps[:steps.index("mark:cold")] + ["mark:end"], actions=["home", "files"])
    return case


def load_run(path, image, case, config, symbols):
    events = records(path / "stdout.jsonl")
    head = events[0]
    check(head["flash"]["sha256"] == image["flash"], "wrong image")
    check(head["machine"] == "x3" and head["timing"] == "accurate"
          and head["card"]["in_place"] is False and head["card"]["size_mib"] == 2050
          and Path(head["card"]["source"]).name == path.parent.name + ".img"
          and "base=2026-01-01T09:00:00,clock=vm" in head["qemu"]
          and "sleep=off" in head["qemu"] and not head["ghosting"]
          and any(arg.endswith(",pen=2200") for arg in head["qemu"]), "run configuration")
    steps = [r for r in events if r["type"] == "step"]
    check(events[-1]["type"] == "end" and events[-1]["ok"] and all(s["ok"] for s in steps),
          "incomplete run")
    check([s["text"] for s in steps] == case["steps"], "input schedule mismatch")
    pictures = {}
    for shot in steps:
        command, _, arg = shot["text"].partition(":")
        check(shot["step"] == command, "wrong step type")
        if command in ("mark", "shot"):
            check(shot["name"] == arg, "mislabeled step")
        if shot["step"] == "shot":
            name = shot["name"]
            check(shot["size"] == [528, 792] and re.fullmatch("[a-f0-9]{64}", shot["pixels_sha256"]),
                  "invalid picture " + name)
            png = path / "run" / "shots" / (name + ".png")
            check(png.is_file() and png.stat().st_size, "missing picture " + name)
            pictures[name] = [shot["pixels_sha256"], digest(png)]
    log = (path / "run/log.txt").read_text()
    console = records(path / "run/console.jsonl")
    issues = check_logs(log, console)
    trace = read_spy(path / "spy.txt")
    check(bool(trace[4]) == symbols, "wrong counter mode")
    windows = timeline(steps, trace[0])
    values = {k: measure(windows[k], trace, console, config["waits"]) for k in case["actions"]}
    inputs = {k: [t for t, _ in w[2]] for k, w in windows.items()}
    return dict(pictures=pictures, sampled_ns=inputs, issues=issues, values=values,
                outside_range_lines=log.count("Outside range"))


def verdict(action, samples):
    for run in samples:
        if "error" in run:
            return run["error"]
        if run["issues"]:
            return "omitted output or allocation refusal"
    order = list(samples[0]["pictures"])
    if action not in order:
        return "missing or reordered picture"
    index = order.index(action)
    if any(list(r["pictures"])[:index + 1] != order[:index + 1] for r in samples):
        return "missing or reordered picture"
    for shot in order[max(0, index - 1):index + 1]:
        if len({tuple(run["pictures"][shot]) for run in samples}) != 1:
            return "different settled picture " + shot
    return None


def compare_wall(samples):
    left, right = samples
    a, b = samples.values()
    margin = max(30, 0.01 * max(mean(a), mean(b)))
    return dict(wall_delta_ms=round(mean(b) - mean(a), 3), margin_ms=round(margin, 3),
                lower_wall=(left if max(a) + margin < min(b) else
                            right if max(b) + margin < min(a) else "unknown"))


def score(root, config, sides=None, repeats=7):
    check(digest(root / "emulator-identity.json") == config["emulator"], "emulator mismatch")
    if sides is None:
        check(digest(root / "prefix.bin") == config["prefix"], "wrong boot prefix")
    else:
        check(len(set(sides)) == len(sides) >= 2 and repeats >= 2, "need distinct sides and repeats")
    result = dict(config=config, cases={}, actions={})
    for name, case in config["cases"].items():
        folder = root / name
        runs = {}
        if sides is None:
            plan = {key: (side, 1, key.startswith("symbol-")) for key, side in RUNS.items()}
        else:
            count = repeats if name in ("epub", "library", "keyboard") else 2
            plan = {f"{side}-{i}": (side, i, bool(config["images"][side]["elf"]))
                    for side in sides for i in range(1, count + 1)}
        try:
            meta = json.loads((folder / "meta.json").read_text())
            check(meta["card"] == case["sd_sha256"] and meta["file_sha"] == case["sha256"]
                  and meta["steps"] == case["steps"] and meta["penalty_ns"] == config["cache"]["penalty_ns"]
                  and digest(folder / "sd.gz") == case["sd_gz_sha256"], "wrong SD snapshot")
            for run, (role, i, symbols) in plan.items():
                try:
                    runs[run] = load_run(folder / run, config["images"][role], schedule(case, i), config, symbols)
                except (OSError, ValueError, IndexError, KeyError, TypeError) as exc:
                    runs[run] = {"error": str(exc)}
        except (OSError, ValueError, KeyError, TypeError) as exc:
            runs = {run: {"error": str(exc)} for run in plan}
        result["cases"][name] = runs
        for action in case["actions"]:
            groups = {side: [key for key, (role, i, _) in plan.items()
                             if role == side and action in schedule(case, i)["actions"]]
                      for side in sides or ("cp", "crust")}
            reason = verdict(action, [runs[k] for group in groups.values() for k in group])
            row = dict(case=name, unknown=reason, paired=0 if reason else len(next(iter(groups.values()))))
            if not reason:
                times = {side: [runs[r]["values"][action]["wall_ms"] for r in group]
                         for side, group in groups.items()}
                if sides is None:
                    row.update(compare_wall(times))
                else:
                    row["wall_ms"] = times
                    row["pairs"] = [dict(sides=[a, b], **compare_wall({a: times[a], b: times[b]}))
                                    for a, b in itertools.combinations(sides, 2)]
            result["actions"][action] = row
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recordings", type=Path)
    parser.add_argument("sides", nargs="*")
    parser.add_argument("--pins", type=Path)
    parser.add_argument("--repeats", type=int, default=7)
    args = parser.parse_args()
    pins = args.pins or (args.recordings / "pins.json" if args.sides else WINDOWS)
    report = score(args.recordings, json.loads(pins.read_text()), args.sides or None, args.repeats)
    print(json.dumps(report, indent=2))
