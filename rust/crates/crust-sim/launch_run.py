"""Replay Settings walks captured by the pinned X3 launch lane."""
import argparse
import json
from pathlib import Path

import ledger
import settings_run
from lane_kit import lanes
from panel import form, requests
import themes

GROUPS = ("about", "fac-nested", "lang", "preview", "remap", "remap-reset", "sections", "timeout")
CASES = {f"launch/x3-o0-d{dark}-{group}" for dark in (0, 1) for group in GROUPS}


def recording(path, name, build, traced):
    manifest = json.loads((path / "manifest.json").read_bytes())
    source = ledger.ROOT / "test/ui_screens/lane_kit/launch.py"
    if (manifest["name"] != name or manifest["harness"] != lanes.HARNESS
            or manifest["source"] != ledger.sha(source)):
        raise ValueError(f"{name}: wrong launch recording or harness")
    if manifest["build"] != build or manifest["traced"] != traced:
        raise ValueError(f"{name}: wrong launch image")
    files = {str(p.relative_to(path)): ledger.sha(p) for p in path.rglob("*")
             if p.is_file() and p != path / "manifest.json" and p.suffix != ".img"}
    if files != manifest["files"]:
        raise ValueError(f"{name}: changed launch files")
    settings = json.loads((path / "settings.json").read_bytes())
    seed = json.loads((path / "seed.json").read_bytes())
    if (settings["orientation"] != 0 or settings["screenInverted"] != int("-d1-" in name)
            or seed["/.crosspoint/settings.json"] != ledger.sha(path / "settings.json")):
        raise ValueError(f"{name}: wrong launch settings")
    case = path / "old"
    run = case / "run/run.jsonl"
    events = [json.loads(line) for line in run.read_text().splitlines()]
    steps = [e for e in events if e["type"] == "step"]
    ledger.first_difference("walk", (path / "steps").read_text().splitlines(), [e["text"] for e in steps])
    pair, = json.loads((path / "pair.json").read_bytes())
    shots = [e["name"] for e in steps if e["step"] == "shot"]
    if not shots or len(set(shots)) != len(shots) or shots != [s[0] for s in pair["shots"]]:
        raise ValueError(f"{name}: missing launch pictures")
    rows, _, refreshes = ledger.guard_pair.wire(case / "wire.txt")
    end = events[-1]
    if end["type"] != "end" or not end["ok"] or refreshes != end["metrics"]["panel_refreshes"]:
        raise ValueError(f"{name}: incomplete launch")
    # These walks have the default theme and no battery override.
    inputs = dict(theme=settings.get("uiTheme", themes.DEFAULT), gauge_overrides={}, default_display_percent=80)
    if name.endswith("-preview"):
        if "base=2026-01-01T09:00:00,clock=rt" not in events[0]["qemu"] or end["duration_s"] >= 59:
            raise ValueError(f"{name}: expected the launch lane's fixed RTC minute")
        inputs["rtc_realtime"] = True
    return dict(panel=form(rows, requests(case)), inputs=inputs, card=pair["files"],
                seed=seed, shots=shots)


def check(args, name, parts, root):
    path = args.recordings / name
    run = path / "old/run"
    settings_run.drive(args, name, parts, root, run / "run.jsonl", path / "busy",
                       path / "input.img", run / "card.img", parts["seed"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("tools", "build", "recordings"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--heap", type=int, required=True)
    parser.add_argument("--runs", type=int, choices=(1, 2), default=2)
    parser.add_argument("names", nargs="*")
    args = parser.parse_args()
    args.replay = True
    names = args.names or sorted(CASES)
    if not set(names) <= CASES or len(set(names)) != len(names):
        parser.error("expected distinct X3 Settings launch cases")
    build = {f: ledger.sha(args.build / f) for f in ("firmware.bin", "firmware.elf")}
    with ledger.guard_pair.trace_build(args.build) as image:
        traced = ledger.sha(image / "firmware.bin")
    for name in names:
        parts = recording(args.recordings / name, name, build, traced)
        settings_run.repeat(args, name, parts, check)


if __name__ == "__main__":
    main()
