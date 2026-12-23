"""Hard task limits and approved inherited bounds for the linked X3 inventory."""

import json
from pathlib import Path

import replay_owners as owners
import replay_paths as paths
from replay_paths import PRE_SLEEP, SETTINGS_OPTION, WIFI_POLL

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

RESERVE = 800

# Maintainer decision C, 22 Dec 2026. Pre-sleep plugin toast only.
TOAST = {
    "xp_qr_replay": 8064,             # Release 3: 7776 B.
    "xp_text_settings_replay": 8032,  # Release 3: 7712 B.
    "xp_crash_replay": 7808,          # Release 3: 7680 B.
}

# The shorter pre-sleep paths have separate ceilings even where the
# Wi-Fi poll sets the maximum for the same export.
WIFI_TOAST = {
    "xp_menu_replay": 9024,           # 7360 B free.
    "xp_recorded_list_replay": 8752,  # 7632 B free.
    "xp_update_replay": 8864,         # 7520 B free.
    "xp_wifi_replay": 8816,
    "xp_transfer_replay": 8928,
    "xp_catalog_replay": 8992,
    "xp_hub_replay": 9104,
    "xp_ko_settings_replay": 8992,
    "xp_manual_sync_replay": 9040,
    "xp_opds_replay": 9104,
    "xp_plugin_catalog_replay": 9120,
}
SLEEP_TOAST = {
    "xp_keyboard_prepare": 8032,      # 8352 B free, same stack as replay.
    "xp_keyboard_replay": 8032,       # 8352 B free.
    "xp_menu_replay": 8032,           # 8352 B free.
    "xp_recorded_list_replay": 7760,  # 8624 B free.
    "xp_update_replay": 7872,         # 8512 B free.
    "xp_wifi_replay": 7824,
    "xp_transfer_replay": 7936,
    "xp_catalog_replay": 8000,
    "xp_hub_replay": 8112,
    "xp_ko_settings_replay": 8000,
    "xp_manual_sync_replay": 8048,
    "xp_opds_replay": 8112,
    "xp_plugin_catalog_replay": 8128,
    "xp_details_replay": 8048,
    "xp_home_replay": 7776,
}


def sleep_route(target):
    return target + "/pre-sleep" if target in WIFI_TOAST else target


LOOP = {**TOAST, **WIFI_TOAST, **{sleep_route(key): value for key, value in SLEEP_TOAST.items()}}

# Permanent render ceilings on the 10 KiB stack.
# The direct section start has a shorter prefix than book_initial_section.
RENDER_STACK = 10240
RENDER_LIMIT = RENDER_STACK - 1536
SECTION_START = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::start"
STARTUP = "xp_splash_replay/section-start"
RENDER = {
    "xp_splash_replay": 7264,         # 2976 B free.
    STARTUP: 6000,                    # 4240 B free.
    "xp_text_settings_replay": 6352,  # 3888 B free.
    "xp_recorded_list_replay": 5984,  # 4256 B free.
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
    capture = path[-1].startswith("(anonymous namespace)::PopupPresentation::capture(")
    if row["task"] == "loop":
        if target in WIFI_TOAST and tuple(path) == WIFI_POLL:
            return target
        if target in SLEEP_TOAST and tuple(path) == PRE_SLEEP:
            return sleep_route(target)
        if target in TOAST and capture and owners.BEFORE_SLEEP in path and "xp_ffi::plugin::drain::replay" in path:
            return target
    elif row["task"] == "render":
        if target == "xp_recorded_list_replay" and tuple(path) == SETTINGS_OPTION:
            return target
        if target == "xp_splash_replay" and owners.EPUB + "book_popup" in path:
            popup = capture or path[-1].startswith("(anonymous namespace)::drawSourcePopup(")
            if popup and owners.EPUB + "book_initial_section" in path:
                return target
            # The task wrapper, trampoline and render loop precede xp_app_render.
            if capture and path[3:6] == ["xp_app_render", owners.EPUB + "render", SECTION_START]:
                return STARTUP
        if target == "xp_text_settings_replay":
            if owners.TEXT_POPUP in path and path[-1].startswith("ReaderOptionAccess::request("):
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
        limit = limits[task] - RESERVE
        if route:
            limit = (LOOP if task == "loop" else RENDER)[route]
            used[name] = dict(total=total, ceiling=limit)
        if task == "render":
            limit = min(limit, RENDER_LIMIT)
        if total > limit:
            failures.append(("replay/" + name, total, limit))
    return used, failures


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
