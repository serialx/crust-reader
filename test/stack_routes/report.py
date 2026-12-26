"""Check budgets against the integrated baseline and print the protected X3 routes."""

import json
import sys
from collections import Counter
from pathlib import Path

from budgets import (
    ALL, COMBINED, IN_MEMORY, KEYBOARD, RENDER_STACK, RESERVE, SLEEP, check,
    check_conditions, combined_budgets, named_conditions, replay_budgets, replay_route, sleep_reference, text_budgets,
)
from json_routes import baseline_kind
import open_routes
import popup_layer as popups
import replay
import xtc_chapters
import wifi_suffix
from screen_stack import BASE as SCREEN_BASE

out = Path(sys.argv[1])
here = Path(__file__).resolve().parent
work = out / "stack/candidate/default"


def read(path):
    return json.loads(path.read_bytes())


baseline = read(here / "data/totals.json")
measurement = read(work / "selected-production-chains.json")
identity = measurement["elf_sha256"]
routes = measurement["routes"]
sleep = read(out / "sleep-continuations.json")
assert identity == sleep["elf"]
changes = {}
failures = []


def gate(name, before, after, ceiling):
    if before != after:
        changes[name] = [before, after]
    try:
        check(name, before, after, ceiling)
    except ValueError as failure:
        failures.append(failure.args[0])


assert routes.keys() == baseline["routes"].keys()
if identity == SCREEN_BASE:
    # The pinned historical reference predates the stored Rust callbacks.
    continuations = dict(maxima={}, routes=[], matched={})
else:
    continuations = read(out / "replay-stack.json")
    assert continuations["elf"] == identity
matched = continuations["matched"]
joined = {}
pinned = open_routes.load() if continuations["routes"] else {}
for name, route in routes.items():
    before = KEYBOARD.get(name, baseline["routes"][name])
    task = route["task"]
    match = matched.get("inherited/" + name)
    charge = route["total"]
    if match:
        route["total"] = max(charge, match["total"])
        # Gate the original part here and the joined total once below. Still
        # report the inclusive change.
        charge = max(charge, match["before"])
    if task in ("loop", "render"):
        if match:
            joined[name] = "inherited/" + name
        gate(name, before, charge, replay.LIMITS[task])
        if route["total"] != before:
            changes[name] = [before, route["total"]]
    else:
        # Ruling 206. Pin the inherited QR prefix to the linked head (+16 B).
        assert (task, name) == ("excluded-render", "owned-qr-encoder-INHERITED-EXCEPTION")
        if any(frame["name"] == "xp_ffi::app::qr::fill" for frame in route["frames"]):
            # Rust can use less stack. Keep the old maximum for this prefix.
            gate(name, before + 16, route["total"], before + 16)
        else:
            assert route["total"] == before + 16

sleep_reference(sleep, baseline["sleep"])
for name, rows in sleep["rows"].items():
    for kind, row in rows.items():
        reference_kind = baseline_kind(rows, baseline["sleep"][name], kind)
        label = name + "/" + kind
        before = SLEEP.get(label, baseline["sleep"][name][reference_kind])
        charge = row["total"]
        match = matched.get("sleep/" + label)
        if match:
            joined[label] = "sleep/" + label
            charge = max(charge, match["before"])
        gate(label, before, charge, 8192)
        if match and match["total"] > charge:
            changes[label] = [before, match["total"]]

protected = {}
for name, key, ceiling in [
    # Ruling 204. Head adds layout_pass (240 B). with_shaping, visual_advance and
    # advance_pair replace the advance closure on both dictionary paths.
    ("Dictionary forward", "d1-forward-b1-definition-parser-step-metric-0", 7008),
    ("Dictionary recovery", "d1-recover-b1-definition-parser-step-metric-0", 7072),
    ("Definition header", "o4b-definition-header-theme", 6272),
    ("Bookmark header", "owned-list-header-bookmarks", 6320),
    ("Keyboard truncation", "rust-keyboard-sdk-key-truncate-sd-open", 6576),
    ("Keyboard measurement", "rust-keyboard-sdk-key-measure-sd-open", 6448),
]:
    protected[name] = (routes[key]["total"], ceiling)
protected["Cover + Custom fallback"] = (
    sleep["rows"]["cover -> custom/source open"]["fatal"]["total"],
    6768,
)
book_get = read(work / "file-get-bindings.json")["routes"]
assert len(book_get) == 111
protected["File GET maximum"] = (max(routes[key]["total"] for key in book_get), 8192)

wifi = read(here / "data/wifi.json")
for symbol in read(work / "rebind-proof.json").get("IDF exception stubs", {}):
    definitions = wifi["definitions"]
    del definitions[symbol]
    definitions["__wrap_" + symbol] = [dict(frame=16, targets={"abort": 1})]
    targets = definitions["operator new(unsigned int)"][0]["targets"]
    targets["__wrap_" + symbol] = targets.pop(symbol)
prefixes = read(work / "wifi-prefixes.json")
assert prefixes["elf_sha256"] == identity
entries = {route["frames"][-1]["name"]: [] for route in prefixes["routes"].values()}
members = {name: [] for name in wifi["definitions"]}
with (work / "resolved-calls.jsonl").open() as stream:
    for line in stream:
        row = json.loads(line)
        name = row["name"]
        if name in entries:
            entries[name].extend(call["name"] for call in row["calls"])
        if name in members:
            members[name].append(
                dict(frame=row["frame"], targets=Counter(call["name"] for call in row["calls"]))
            )
wifi_suffix.check_entry(prefixes["routes"], wifi["definitions"], entries)
assert members == wifi["definitions"], "Requalify the changed Wi-Fi physical suffix"
for name, key, ceiling in [
    # Ruling 206. The resident Wi-Fi renderer holds the shaping callback
    # and, on raster, drawPositionedGlyphRun across the lookup.
    ("Wi-Fi fatal measurement", "wifi_measure", 6192),
    ("Wi-Fi fatal raster", "wifi", 6240),
]:
    protected[name] = (prefixes["routes"][key]["total"] + wifi["suffix"], ceiling)

metadata = read(out / "metadata/RESULT.json")
prefix = read(out / "SLEEP-STACK.json")["candidate"]
assert metadata["elf_sha256"] == prefix["elf_sha256"] == identity
spec = read(here / "x3-default-sleep-event.json")
if "sidecar parser" in prefix["branches"]:
    routes_spec = spec["routes"]
    base = routes_spec["metadata document"][:-1]
    for name in ("JSON adapter text", "JSON adapter integer", "JSON adapter pair"):
        del routes_spec[name]
    routes_spec["sidecar parser"] = base + ["xp_ffi::plugin::sidecar::parse"]
    fields = prefix["branches"]["sidecar fields"]["frames"][-1]["name"]
    assert fields.startswith("<xp_ffi::json::Value>::unique_members::<") or fields == "<xp_ffi::json::Value>::members"
    routes_spec["sidecar fields"] = base + [fields]
runtime, = [edge for edge in prefix["edges"] if edge.get("table") == "appRuntime()::runtime + 0x64"]
for name, chain in spec["routes"].items():
    # metadata.py verifies the five calls around delivery, the save and sync in either caller.
    actual = [frame["name"] for frame in prefix["branches"][name]["frames"]]
    if runtime["caller"] == "xp_app_loop":
        assert chain[3:6] == ["xp_app_loop", "xp_ffi::app::driver::sleep", "xp_ffi::app::driver::sleep_events"]
        assert actual == chain[:4] + chain[5:], name
    else:
        assert actual == chain, name
fatal = metadata["roots"][spec["metadata_continuation"]]["fatal"]["bytes"]
bound = prefix["branches"]["emitter"]["sum"] + fatal
gate("Sleep-entry plugin metadata fatal", 6704, bound, spec["gate"])
protected["Sleep-entry plugin metadata fatal"] = (bound, spec["gate"])

for name, (value, ceiling) in protected.items():
    # Ruling 205 permits exactly the remaining 80 and 208 B.
    allowed = ceiling + {"Keyboard truncation": 80, "Keyboard measurement": 208}.get(name, 0)
    if value > allowed:
        failures.append((name, value, allowed))
    print(f"{name:36} {value:5} / {allowed:5} B")
used, conditions, combined, sleep_popups, ties = {}, {}, {}, {}, {}
if identity != SCREEN_BASE:
    memory = read(out / "replay-resident.json")
    assert memory["elf"] == identity
    assert memory["matched"].keys() == matched.keys()
    # A target can fail on multiple prefixes. Identify each in its
    # inventory, including smaller failures below its peak.
    for file, data, limits, note in (("replay-resident.json", memory, IN_MEMORY, " (in memory)"),
                                     ("replay-stack.json", continuations, ALL, "")):
        rows = data["routes"]
        used, violations = replay_budgets(rows, limits)
        for name, total in sorted(popups.lanes(rows).items()):
            sleep_popups[name + note] = total
            print(f"{name + note:36} {total:5} / {limits[name.partition('/')[0]]:5} B")
        failures.extend((name + note, total, limit) for name, total, limit in violations)
        if violations:
            for index, row in enumerate(rows):
                for name, total, limit in replay_budgets([row], limits)[1]:
                    print(f"FAIL {name} {total} > {limit} B at {file} routes[{index}] pc={row['pc']}")
        # The join of a recorded route and a stored replay. A listed open
        # route is counted once, above.
        joins = {name: data["matched"][key]["replay"] for name, key in joined.items()}
        for name, total, limit in combined_budgets(joins, rows, limits):
            if note or not open_routes.listed(rows[joins[name.removeprefix("combined/")]], limits, pinned):
                failures.append((name + note, total, limit))
                print(f"FAIL {name} {total} > {limit} B in {file}")
    peaks = named_conditions(continuations["routes"], continuations["tails"],
                             {name: matched[key] for name, key in joined.items()})
    conditions, changed = check_conditions(peaks)
    failures.extend(changed)
    ties = {name: winners for name, winners in peaks.items() if len(winners) > 1}
    for name, winners in sorted(ties.items()):
        for winner in winners:
            print(f"TIE {name} {winner['total']} B at replay-stack.json routes[{winner['row']}] "
                  f"{winner['target']} ({winner['condition']})")
    for name in COMBINED.keys() & joins.keys():
        key, ceiling = "combined/" + name, COMBINED[name]
        combined[key] = dict(total=continuations["routes"][joins[name]]["total"], ceiling=ceiling, condition=conditions[key])
        print(f"{key:36} {combined[key]['total']:5} / {ceiling:5} B (named ceiling)")
replay_totals = {}
for name, row in sorted(continuations["maxima"].items()):
    ceiling = ALL[row["task"]]
    value = row["total"]
    changes["replay/" + name] = [0, value]
    replay_totals[name] = dict(total=value, margin=ceiling - value, pc=row["pc"],
                               physical_free=(RENDER_STACK if row["task"] == "render" else 16384) - value,
                               margin_8192=8192 - value, above_7092=value > 7092)
    task, target = name.split("/", 1)
    route = replay_route(row, target)
    key = task + "/" + route if route else None
    if key in used:
        print(f"{key:36} {value:5} / {used[key]['ceiling']:5} B (named ceiling)")
    else:
        print(f"{name:36} {value:5} / {ceiling:5} B")

if identity != SCREEN_BASE:
    chapters = read(out / "xtc-chapters.json")
    assert chapters["elf"] == identity
    ordinary = {task: limit - RESERVE for task, limit in replay.LIMITS.items()}
    lines, violations = xtc_chapters.budgets(chapters, ordinary)
    failures.extend(violations)
    for name, value, limit in lines:
        print(f"{name:36} {value:5} / {limit:5} B")
text_paints = {}
if identity != SCREEN_BASE:
    # The deepest linked ending of each text paint, with no exception list.
    # The four keyboard bounds keep their own limit.
    named = {"inherited/" + name: value for name, value in KEYBOARD.items()}
    for file, limits in (("text-paint-resident.json", IN_MEMORY), ("text-paint-stack.json", ALL)):
        deeper = read(out / file)
        assert deeper["elf"] == identity
        text_paints, violations = text_budgets(deeper["routes"], limits, named)
        failures.extend((f"{name} in {file}", *rest) for name, *rest in violations)
        for (screen, task), row in sorted(text_paints.items()):
            if row["over"]:
                print(f"FAIL text paint {task}/{screen}: {row['over']} of {row['routes']} deeper routes "
                      f"above {row['limit']} B, maximum {row['total']} B in {file}")

summary = dict(
    elf=identity,
    reference=baseline["elf"],
    routes=len(routes),
    continuations=sum(map(len, sleep["rows"].values())),
    changes=changes,
    failures=failures,
    protected=protected,
    replay=replay_totals,
    replay_ties=ties,
    replay_ceilings={name: dict(row, condition=conditions[name]) for name, row in used.items()} | combined,
    text_paints={task + "/" + screen: row for (screen, task), row in text_paints.items()},
    sleep_popups=sleep_popups,
    replay_routes=len(continuations["routes"]),
    replay_changed={k: m["total"] for k, m in matched.items() if m["total"] > m["before"]},
)
(out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
print(
    f"{summary['routes']} routes, {summary['continuations']} sleep continuations, {len(changes)} changed totals"
)
code, lines = open_routes.verdict(failures, continuations["routes"], ALL, pinned)
print("\n".join(lines))
if failures:
    print(f"{len(failures)} stack budget failures (see summary.json). First five: {failures[:5]}")
raise SystemExit(code)
