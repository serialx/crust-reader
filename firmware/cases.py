#!/usr/bin/env python3
"""Run X3 and X4 capture.py cases against step 81 without using the product's IDF heap walker."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import redirect_stdout
from functools import partial
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SCREENS = ROOT / "test/ui_screens"
STORE = Path("/tmp/crust/keep/val81/c/runs")
BUILD = HERE / "target/ui_oracle"
IDENTITY = Path("/tmp/crust/emu/emulator-identity.json")
GDB = Path("/tmp/crust/keep/gdb-wrapper")


def photos(folder):
    shots = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in (folder / "run/shots").glob("*.png")}
    if not shots:
        raise ValueError(f"no screenshots in {folder}")
    return shots


def reference(name):
    if not re.fullmatch("x[34]-[a-zA-Z0-9_-]+", name):
        raise ValueError("expected an X3 or X4 capture.py case name")
    case = STORE / name / name
    if not (case / "wire").is_file():
        raise ValueError(f"no stored recording for {name}")
    return case


def refresh_command(name):
    # Only the default X4 panel is SSD1677. 0x12 is its software reset.
    return 0x20 if name.startswith("x4-") and "-panel-uc" not in name else 0x12


def compare(base, case):
    import guard_pair
    import stored_card

    def record(path):
        rows = json.loads((path.parent / "manifest.json").read_bytes())["runs"]
        row, = (e for e in rows if e["name"] == path.name)
        return stored_card.compared(path, row)

    before = photos(base)
    after = photos(case)
    old, _, a = guard_pair.wire(base / "wire", refresh_command(case.name))
    new, _, b = guard_pair.wire(case / "wire", refresh_command(case.name))
    left, screenshots = record(base)
    right, current = record(case)
    return dict(name=case.name, pictures=len(before),
                changed_shots=sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k)),
                changed_files=sorted(k for k in left.keys() | right.keys() if left.get(k) != right.get(k)),
                screenshots_match=screenshots == current,
                records=[len(old), len(new)], refreshes=[a, b], wire_match=old == new)


def board_steps(steps):
    # SD transfer time can exceed the idle window while decoding large
    # pictures and enumerating dictionaries. Observe the actual completion,
    # without changing key edges or dropping pictures from the contract.
    waits = {
        "shot:about": ["wait:2", "wait-quiet:1"],
        "shot:dictionary-zip": ["wait-log:Entering activity: DictionaryDefinition", "wait-quiet:2"],
        "shot:dictionary-order": ["wait-log:Settings bands=", "wait-quiet:1"],
        "shot:image-large-gray": ["wait-log:Entering activity: BmpViewer", "wait:16", "wait-quiet:3"],
        "shot:image-large-mono": ["wait:12", "wait-quiet:2"],
        "shot:indic-list": ["wait-log:Reader list bands="],
        # The ten-second memory report can arrive between covers. Finish
        # Home before the first key selects Settings or opens a recent book.
        "mark:before-sleep-daily-reader-before": ["wait-quiet:3"],
        "mark:before-sleep-daily-settings-before": ["wait-quiet:3"],
        "shot:sleep-daily-home-2-before": ["wait-quiet:3"],
        "shot:sleep-daily-home-3-before": ["wait-quiet:3"],
    }
    return [part for step in steps for part in (*waits.get(step, ()), step)]


def capture_one(out, name, build, gdb=GDB):
    # Scope the process hook and the harness's theme selection to this child.
    sys.path.insert(0, str(SCREENS))
    import core_set
    import receipts
    import capture
    import contracts
    import fault

    ordinary = capture.steps_for
    capture.steps_for = contracts.steps_for = lambda *args: board_steps(ordinary(*args))
    fault.run_with_breakpoint = partial(fault.run_with_breakpoint, esp_hal=True)

    case = out / name
    args = argparse.Namespace(plugin=None, names=[name], build=build, emulator_identity=IDENTITY, out=out, gdb=gdb)
    identity = receipts.environment(args)["emulator"]

    class Trace(subprocess.Popen):
        def __init__(self, cmd, *rest, **kwargs):
            if isinstance(cmd, list) and cmd[:2] == [identity["cli"], "run"]:
                cmd.extend(["--qemu-arg=-trace", "--qemu-arg=qmp_enter_qom_set",
                            "--qemu-arg=-trace", "--qemu-arg=esp32c3_cpu_clock",
                            "--qemu-arg=-plugin", f"--qemu-arg={identity['wire_plugin']},out={case}/wire"])
            super().__init__(cmd, *rest, **kwargs)

    subprocess.Popen = Trace
    with open(os.devnull, "w") as quiet, redirect_stdout(quiet):
        try:
            core_set.capture_cases(args)
        finally:
            subprocess.Popen = Trace.__base__


def worker(out, name, build):
    sys.path.insert(0, str(SCREENS))
    import receipts

    base = reference(name)
    case = out / name
    with receipts.slot(range(1, 5)):
        capture_one(out, name, build)
    from card_check import check
    status = check(case / "run/card.img")
    (out / "fsck.txt").write_text(status.stdout + status.stderr)
    result = compare(base, case)
    result["fsck"] = status.returncode
    (out / "comparison.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result, separators=(",", ":")), flush=True)
    return int(bool(result["fsck"] or result["changed_shots"] or result["changed_files"] or not result["screenshots_match"]))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--list", type=Path)
    p.add_argument("--build", type=Path, default=BUILD)
    p.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    p.add_argument("names", nargs="*")
    args = p.parse_args()
    names = list(args.names)
    if args.list:
        names.extend(line.strip() for line in args.list.read_text().splitlines() if line.strip())
    if not names or len(set(names)) != len(names):
        p.error("supply at least one case and no duplicates")
    try:
        for name in names:
            reference(name)
    except ValueError as e:
        p.error(str(e))
    build = args.build.resolve()
    for filename in ("firmware.bin", "firmware.elf", "bootloader.bin", "partitions.bin"):
        if not (build / filename).is_file():
            p.error(f"image missing {filename} in {build}")
    out = args.out.resolve()
    if args.worker:
        if len(names) != 1:
            p.error("one case per process")
        return worker(out, names[0], build)
    if out.exists() and any(out.iterdir()):
        p.error("use a new or empty output directory")
    out.mkdir(parents=True, exist_ok=True)
    lib = [str(SCREENS), str(Path.home() / "pio-slots/crust-offline-kit/pylib"),
           str(Path.home() / ".platformio/penv/lib/python3.13/site-packages")]
    os.environ["PYTHONPATH"] = os.pathsep.join(lib)

    def run(name):
        command = [sys.executable, "-B", str(Path(__file__).resolve()), "--worker", "--build", build, "--out", out / name, name]
        status = subprocess.run(command, cwd=ROOT).returncode
        if status:
            print(f"{name} failed", file=sys.stderr)
        return status

    with ThreadPoolExecutor(max_workers=2) as pool:
        codes = list(pool.map(run, names))
    return int(any(codes))


if __name__ == "__main__":
    sys.exit(main())
