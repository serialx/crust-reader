"""Compare the reader QR open, close and warm reopen on two ui_oracle builds."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

from flash_image import composed_sha256
from reference import compare, wire
from wire_receipt import record_wire

SCREENS = Path(__file__).resolve().parents[1] / "ui_screens"
sys.path.insert(0, str(SCREENS))
from capture import activity_at, records, save, sha, steps_for
from fixtures import prepare


def capture(build, panel, case, tools, trigger):
    machine = "x4" if panel == "ssd1677" else "x3"
    suite = json.loads((SCREENS / "screens.json").read_text())
    group = next(g for g in suite["groups"] if g["id"] == "qr")
    case.mkdir(parents=True)
    config = case / "config"
    config.mkdir()
    settings = dict(suite["settings"], orientation=0, screenInverted=0)
    settings.update(group["settings"])
    save(config / "settings.json", settings)
    save(config / "state.json", {"showBootScreen": True})
    assets = prepare(case, group["fixture"])
    steps = steps_for(group, machine)
    # Back restores the menu on the QR item, so Confirm reopens it directly.
    steps += ["heap:open", "press:back", "wait-quiet:2", "shot:closed", "heap:closed"]
    steps += ["press:confirm", "wait-quiet:2", "shot:reopen", "heap:reopen"]
    steps += ["press:back", "wait-quiet:2", "press:back", "wait-quiet:2", "shot:reader", "heap:reader"]
    script = case / "steps.txt"
    script.write_text("\n".join(steps) + "\n")
    command = [tools["cli"], "run", str(build), "--machine", machine,
               "--qemu", str(Path(tools["qemu"]).parent), "--sleep", "off",
               "--rtc", "2026-01-01T09:00:00", "--input-quiet", "200",
               "--timeout", "180", "--out", str(case / "emu"), "--script", str(script),
               "--qemu-arg=-plugin", f"--qemu-arg={tools['wire_plugin']},out={case}/wire.txt"]
    if panel == "uc8279d":
        command.extend(["--qemu-arg=-global", "--qemu-arg=uc8279.uc8253=off"])
    for path in sorted(config.iterdir()):
        command.extend(["--put", str(path) + "=/.crosspoint"])
    for path, target in assets:
        command.extend(["--put", str(path) + "=" + target])
    subprocess.run(command, check=True)
    console = records(case / "emu/console.jsonl")
    events = records(case / "emu/run.jsonl")
    shots = [(e["name"], activity_at(console, e["t"])) for e in events if e.get("step") == "shot"]
    if shots != [("qr", "QrDisplay"), ("closed", "EpubReaderMenu"),
                 ("reopen", "QrDisplay"), ("reader", "EpubReader")]:
        raise ValueError(f"Unexpected reader transitions {shots}")
    record_wire(case, composed_sha256(build, machine, tools["cli"]))
    _, resets, refreshes = wire(case / "wire.txt", trigger)
    if len(resets) != 1 or refreshes != events[-1]["metrics"]["panel_refreshes"]:
        raise ValueError("Unexpected reset or incomplete refresh sequence")
    return case / "wire.txt"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("parent", "candidate", "emulator-identity", "out"):
        parser.add_argument("--" + arg, type=Path, required=True)
    args = parser.parse_args()
    tools = json.loads(args.emulator_identity.read_text())
    for key in ("cli", "qemu", "wire_plugin"):
        if sha(tools[key]) != tools[key + "_sha256"]:
            raise ValueError(f"{key} identity mismatch")
    for panel, trigger in (("uc8253", 0x12), ("ssd1677", 0x20), ("uc8279d", 0x12)):
        out = args.out.resolve() / panel
        before = capture(args.parent.resolve(), panel, out / "parent", tools, trigger)
        after = capture(args.candidate.resolve(), panel, out / "candidate", tools, trigger)
        compare(before, after, trigger)


if __name__ == "__main__":
    main()
