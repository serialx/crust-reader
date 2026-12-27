"""Hard task limits and approved inherited bounds for the linked X3 inventory."""

import json
from pathlib import Path

import popup_layer as popups
import replay_owners as owners
import replay_paths as paths
from replay_paths import SETTINGS_OPTION, WIFI_POLL

# Ruling 205. The resident recordList / xp_ui_plan_scene path costs 880 B
# against 608 B buffered. Only the remaining render headroom is available.
KEYBOARD = {
    "rust-keyboard-sdk-key-truncate-sd-open": 6576,
    "rust-keyboard-sdk-key-measure-sd-open": 6448,
    "rust-keyboard-sdk-key-truncate-sd-read": 6000,
    "rust-keyboard-sdk-key-measure-sd-read": 5872,
}


# Ruling 206. Two historical labels reach one Bitmap.cpp:233 OOM log.
# prepareCover (512), PlacedSleepBitmap::read (368) and the fatal log
# continuation (5408) take the linked total to 8384. No growth permitted.
SLEEP = json.loads((Path(__file__).parent / "data/sleep-reserves.json").read_text())
OVERRUN = {
    "cover drawn + overlay/gray cover regular BMP LSB and MSB image rows " + kind + "/fatal"
    for kind in ("draw failure log", "1-bit allocation or read failure log")
}

# A growing recorded route leaves this much below the task ceiling.
RESERVE = 800

# The ordinary limits. Each stored replay, corrected text route and combined
# route is checked under two conditions. The maintainer approved them on
# 23 Dec 2026 from the corrected audit of text paints.
#
# In memory leaves out three conditions. ALL charges each of them:
# 1. a card font file is opened;
# 2. Indic text is shaped;
# 3. a page picture is read from the book again, because its pixel cache and
#    its picture file are both gone (resident_decode.py).
IN_MEMORY = dict(loop=7392, render=6112)
ALL = dict(loop=8512, render=7360)

# The function that every read of a picture from the book passes.
BOOK_PICTURE = "xp_ffi::app::epub::book_owner::queries::image_stream"

# The condition that each named bound was recorded in.
CONDITIONS = json.loads((Path(__file__).parent / "data/bound-conditions.json").read_text())

# A recorded route joined to a stored replay. Its first part keeps the recorded
# total and the growth check. This one join is above the ordinary limit.
COMBINED = {"d1-transfer-nonselection-noop": 7728}


def condition(chain):
    """Name the condition that the ending of a route needs."""
    if BOOK_PICTURE in chain:
        return "picture read from the book again"
    if "xp_shape_visual" in chain:
        return "Indic text"
    if any(n.startswith(("HalStorage::", "HalFile::", "xp_native_sd_file")) for n in chain):
        return "card font file opened"
    return "card font in memory"


# Plugin toast after a join in the Wi-Fi picker. The toast now runs after
# the drain has unwound, but the poll prefix still keeps these above 8512 B.
# No other loop toast needs a ceiling here. See JOINED for the other joins.
LOOP = {
    "xp_menu_replay": 6944,
    "xp_update_replay": 6832,
    "xp_transfer_replay": 6864,
    "xp_catalog_replay": 6976,
    "xp_hub_replay": 7024,
    "xp_ko_settings_replay": 6976,
    "xp_manual_sync_replay": 7024,
    "xp_opds_replay": 7024,
    "xp_plugin_catalog_replay": 7040,
}
WIFI_TOAST = frozenset(LOOP)

# Permanent render ceilings on the 10 KiB stack.
# The direct section start has a shorter prefix than book_initial_section.
# Its popups are drawn from begin(), after the frame of start() has returned.
RENDER_STACK = 10240
RENDER_LIMIT = RENDER_STACK - 1536
SECTION_START = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::begin"
STARTUP = "xp_splash_replay/section-start"
RENDER = {
    "xp_splash_replay": 5872,
    STARTUP: 5488,
    "xp_text_settings_replay": 5936,
    "xp_recorded_list_replay": 5632,
}
ALIASES = {
    "xp_splash_replay": "section-open-render-prefix",
    "xp_text_settings_replay": "native-textsettings-reject",
}


# One key per ordered prefix and stored export. Shorter calls cannot
# borrow a longer caller's budget even when the capture PC is identical.
JOINED = {}


def register(task, target, suffix, path, ceiling):
    limits = LOOP if task == "loop" else RENDER
    name = target + "/" + suffix
    key = (task, path, target)
    assert key not in JOINED and name not in limits
    JOINED[key] = name
    limits[name] = ceiling


for export, entries in (("xp_transfer_replay", paths.TRANSFER), ("xp_manual_sync_replay", paths.MANUAL_SYNC)):
    for suffix, prefix, peak in entries:
        register("loop", export, suffix, prefix, peak)
for suffix, prefix, peak in paths.HOME:
    register("render", "xp_home_replay", suffix, prefix, peak)
for export, prefix, peak in paths.RETURN_POPUPS:
    register("loop", export, "editor-return", prefix, peak)
for export, prefix, peak in paths.OPTIONS:
    register("render", export, "option", prefix, peak)


def replay_route(row, target):
    """Match both ends of the named route. Other callers keep the reserve."""
    path = row["prefix"]
    named = JOINED.get((row["task"], tuple(path), target))
    if named:
        return named
    capture = path[-1] == popups.CAPTURE
    if row["task"] == "loop":
        if target in WIFI_TOAST and tuple(path) == WIFI_POLL:
            return target
    elif row["task"] == "render":
        if target == "xp_recorded_list_replay" and tuple(path) == SETTINGS_OPTION:
            return target
        if target == "xp_splash_replay" and owners.EPUB + "book_popup" in path:
            popup = capture or popups.asker(path)[-1] == popups.SUBMIT
            if popup and owners.EPUB + "book_initial_section" in path:
                return target
            # The task wrapper, trampoline and render loop precede xp_app_render.
            if capture and path[3:6] == ["xp_app_render", owners.EPUB + "render", SECTION_START]:
                return STARTUP
        if target == "xp_text_settings_replay":
            if owners.TEXT_POPUP in path and popups.asker(path)[-1] == owners.OPTION:
                return target
    return None


def replay_alias(label, row):
    if row["task"] == "loop" and label in ("d1-transfer-nonselection-noop", "d1-transfer-child-exit"):
        target = "xp_transfer_replay"
        return (replay_route(row, target) == target + "/" + label
                and row["targets"].get(target, {}).get("total") == row["total"])
    if row["task"] != "render":
        return False
    return any(label == alias and replay_route(row, target) == target
               and row["targets"].get(target, {}).get("total") == row["total"]
               for target, alias in ALIASES.items())


def combined_limit(name, task, limits):
    """The limit of a recorded route joined to a stored replay."""
    if name in KEYBOARD:
        return 6656
    if name in OVERRUN:
        return 8384
    return COMBINED.get(name, limits[task])


def combined_budgets(joined, routes, limits):
    """Check each joined total once. A named alias is charged by replay_budgets."""
    failures = []
    for name, index in joined.items():
        row = routes[index]
        limit = combined_limit(name, row["task"], limits)
        if row["total"] > limit and not replay_alias(name, row):
            failures.append(("combined/" + name, row["total"], limit))
    return failures


def replay_budgets(routes, limits):
    # A smaller, unrelated path can exceed its ordinary limit even when
    # the export maximum is an approved exception. Check each group.
    peaks = {}
    for row in routes:
        task = row["task"]
        for target, value in row["targets"].items():
            key = (task, target, replay_route(row, target))
            peaks[key] = max(peaks.get(key, 0), value["total"])

    used = {}
    failures = []
    for (task, target, route), total in peaks.items():
        name = task + "/" + (route or target)
        limit = limits[task]
        if route:
            limit = (LOOP if task == "loop" else RENDER)[route]
            used[name] = dict(total=total, ceiling=limit)
        if task == "render":
            limit = min(limit, RENDER_LIMIT)
        if total > limit:
            failures.append(("replay/" + name, total, limit))
    return used, failures


def named_conditions(routes, tails, joined):
    """Collect every row and target at each named maximum, independent of order."""
    peaks = {}

    def reach(name, index, target, value):
        total = value["total"]
        if name not in peaks or total > peaks[name][0]["total"]:
            peaks[name] = []
        if not peaks[name] or total == peaks[name][0]["total"]:
            peaks[name].append(dict(row=index, target=target, total=total,
                                    condition=condition(tails[value["tail"]]["chain"])))

    for index, row in enumerate(routes):
        for target, value in row["targets"].items():
            route = replay_route(row, target)
            if route:
                reach(row["task"] + "/" + route, index, target, value)
    for name in COMBINED.keys() & joined.keys():
        match = joined[name]
        for index in match.get("ties", [match["replay"]]):
            for target, value in routes[index]["targets"].items():
                reach("combined/" + name, index, target, value)
    return peaks


def check_conditions(peaks):
    """A pinned condition must still reach the peak, even when other rows tie."""
    conditions, failures = {}, []
    for name, rows in peaks.items():
        actual = sorted({row["condition"] for row in rows})
        expected = CONDITIONS.get(name)
        if expected in actual:
            conditions[name] = expected
        else:
            conditions[name] = actual[0]
            failures.append((name + " condition", actual, expected))
    return conditions, failures


def release_conditions(peaks, bounds):
    """Only the two splash paths have independent evidence for both endings."""
    names = {"render/xp_splash_replay", "render/" + STARTUP}
    conditions, failures = check_conditions({k: v for k, v in peaks.items() if k not in names})
    qualified = {"card font file opened", "Indic text"}
    evidence = {}
    for name in sorted(names):
        pinned = CONDITIONS[name]
        rows = peaks.get(name, [])
        actual = sorted({row["condition"] for row in rows})
        group = bounds.get(name, {})
        total = max((row["total"] for row in rows), default=0)
        limit = RENDER[name.removeprefix("render/")]
        winners = {key for key, row in group.items() if row["total"] == total}
        conditions[name] = pinned if pinned in actual else next(iter(actual), None)
        evidence[name] = dict(pinned=pinned, actual=actual, bounds=group, ceiling=limit)
        if (pinned not in qualified or not qualified <= group.keys() or not actual
                or not set(actual) <= winners or not winners <= qualified
                or max(row["total"] for row in group.values()) != total or total > limit):
            failures.append((name + " condition", actual, pinned))
    return conditions, failures, evidence


def check(name, before, after, ceiling):
    if name in KEYBOARD:
        assert ceiling == 6656
        before = KEYBOARD[name]
    if name in SLEEP:
        assert ceiling == 8192
        before = SLEEP[name]
    if name in OVERRUN:
        assert before == 8384
        ceiling = before
    if after > ceiling or (name not in KEYBOARD and after > before and ceiling - after < RESERVE):
        raise ValueError((name, before, after, ceiling))


def sleep_reference(sleep, baseline):
    if "slots" in sleep:
        from rust_sleep import references
        references(sleep, baseline, SLEEP)
        return baseline
    candidate = sleep["rows"]
    removed = set(sleep.get("compiled_out", {}))
    if removed:
        assert removed == {k for k in baseline if k.endswith("/scan skipped or invalid entry log")}
        assert removed.isdisjoint(candidate)
        for key in removed:
            del baseline[key]
    # Bitmap::parseHeaders now uses seek64. New branches start at zero,
    # so the normal growth test applies to both continuations.
    assert baseline.keys() <= candidate.keys()
    for name in candidate.keys() - baseline.keys():
        assert name.endswith(" -> HalFile::seek64(unsigned long long)")
        assert set(candidate[name]) == {"returning", "fatal"}
        baseline[name] = {kind: 0 for kind in candidate[name]}
    return baseline


DISPATCH = ("ActivityManager::", "<xp_ffi::app::App>::activity_loop", "<xp_ui::app::Application<xp_ffi::app::Owner>>::")


def text_screen(chain):
    """Name the first screen function below the task and the shared dispatch."""
    for name in chain:
        if name.startswith(DISPATCH):
            continue
        if "xp_ffi::app::" in name or "xp_ffi::page_render::" in name:
            return name
    return chain[-1]


def text_budgets(routes, limits, named):
    """Group the corrected text routes by screen. A named route keeps its bound."""
    groups, failures = {}, []
    for name, row in sorted(routes.items()):
        task = row["task"]
        if task not in limits:
            continue
        bound = named.get(name)
        limit = bound or limits[task]
        key = (text_screen(row["chain"]) + (" [" + name + "]" if bound else ""), task)
        group = groups.setdefault(key, dict(routes=0, over=0, total=0, limit=limit))
        group["routes"] += 1
        group["total"] = max(group["total"], row["total"])
        if row["total"] > limit:
            group["over"] += 1
            failures.append(("text/" + name, row["recorded"], row["total"], limit))
    return groups, failures
