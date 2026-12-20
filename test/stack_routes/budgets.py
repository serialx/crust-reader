"""Hard task limits and approved inherited bounds for the linked X3 inventory."""

import json
from pathlib import Path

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
    if after > ceiling or (name not in KEYBOARD and after > before and ceiling - after < 800):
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
