"""Hard task limits and approved inherited bounds for the linked X3 inventory."""

import json
from pathlib import Path

import replay_owners as owners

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

# Maintainer decision A, 22 Dec 2026. TEMPORARY until the SD font open unit (SDF1).
# The historical label names the same work as the corresponding popup.
TEMPORARY = {
    "xp_splash_replay": (7072, "section-open-render-prefix"),         # Release 3: 7344 B.
    "xp_text_settings_replay": (6352, "native-textsettings-reject"),  # Release 3: 6064 B.
}


def replay_ceiling(row, target):
    """Match both ends of the named route. Other callers keep the reserve."""
    path = row["prefix"]
    capture = path[-1].startswith("(anonymous namespace)::PopupPresentation::capture(")
    if row["task"] == "loop":
        if capture and owners.BEFORE_SLEEP in path and "xp_ffi::plugin::drain::replay" in path:
            return TOAST.get(target)
    elif row["task"] == "render" and target in TEMPORARY:
        if target == "xp_splash_replay":
            popup = capture or path[-1].startswith("(anonymous namespace)::drawSourcePopup(")
            if popup and owners.EPUB + "book_initial_section" in path and owners.EPUB + "book_popup" in path:
                return TEMPORARY[target][0]
        if target == "xp_text_settings_replay":
            if owners.TEXT_POPUP in path and path[-1].startswith("ReaderOptionAccess::request("):
                return TEMPORARY[target][0]
    return None


def replay_alias(label, row):
    if row["task"] != "render":
        return False
    return any(label == alias and replay_ceiling(row, target) is not None
               and row["targets"].get(target, {}).get("total") == row["total"]
               for target, (_, alias) in TEMPORARY.items())


def replay_budgets(routes, limits):
    # A smaller, unrelated path can exceed its ordinary limit even when
    # the export maximum is an approved exception. Check each group.
    peaks = {}
    for row in routes:
        task = row["task"]
        for target, value in row["targets"].items():
            key = (task, target, replay_ceiling(row, target))
            peaks[key] = max(peaks.get(key, 0), value["total"])

    used = {}
    failures = []
    for (task, target, ceiling), total in peaks.items():
        name = task + "/" + target
        ordinary = limits[task] - RESERVE
        if ceiling and total > ordinary:
            used[name] = dict(total=total, ceiling=ceiling)
        limit = ceiling or ordinary
        if total > limit:
            failures.append(("replay/" + name, total, limit))
    for target in TEMPORARY:
        if "render/" + target not in used:
            failures.append(("Remove unused temporary replay ceiling", target))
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
