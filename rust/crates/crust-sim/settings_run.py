"""Drive a stock X3 button case from the seed and compare the independent chip recording."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

import ledger
import wire

BOOT = Path(__file__).parent / "x3-o0-d0-boot/case.txt"
CONTACTS = ("back", "confirm", "left", "right", "up", "down")


def samples(run, busy, inputs):
    steps = [json.loads(line) for line in run.read_text().splitlines()]
    steps = [step for step in steps if step.get("type") == "step"]
    if steps[0]["step"] not in ("ready", "wait-log") or not all(step["ok"] for step in steps):
        raise ValueError("expected a completed cold start")
    fields = dict(line.split(" ", 1) for line in BOOT.read_text().splitlines())
    # Preserve guest intervals relative to the first loop after power release.
    # A wait-log start is anchored at the firmware time of its log line. A ready start
    # ends at the first memory report, seconds after the Home line in home_fw_ms, so
    # its presses keep the guest clock of the recording.
    release = steps[0].get("fw_ms", steps[0]["guest_ms"])
    zero = steps[0]["guest_ms"]
    contacts = []
    for previous, event in zip(steps, steps[1:]):
        if event["step"] == "press":
            tick = release + previous["guest_ms"] - zero
            mask = 1 << CONTACTS.index(event["key"])
            contacts.extend((tick, mask, tick + event["hold_ms"], 0))
        elif event["step"] not in ("wait-quiet", "wait", "shot", "heap", "mark", "hmp", "wait-log"):
            raise ValueError(f"unserved input {event['step']}")
    if contacts:
        fields["buttons"] += " " + " ".join(map(str, contacts))
    fields["until"] = str(release + steps[-1]["guest_ms"] - zero)
    # fault.py injects Grid directly into guest RAM after the X3 load
    # discarded it. There is no corresponding board input.
    if inputs["theme"] == 4:
        raise ValueError("Grid requires the emulator RAM injection")
    gauge = inputs["gauge_overrides"]
    if gauge.keys() - {"soc"}:
        raise ValueError(f"unserved gauge input {gauge}")
    fields["battery_percent"] = str(gauge.get("soc", inputs["default_display_percent"]))
    fields["busy"] = busy.read_text().strip()
    return "".join(f"{k} {v}\n" for k, v in fields.items())


def compare(tools, events, log, panel):
    raw = subprocess.check_output([tools / "recorder", events])
    reset, data = raw.split(b"\n", 1)
    rows = [reset.decode(), *wire.host_rows(memoryview(data))]
    requests = [("full", "half", "fast")[int(line.split()[1])]
                for line in log.splitlines() if line.startswith("request ")]
    for key, actual in (("cs", rows), ("requests", requests)):
        expected = panel[key]
        ledger.first_difference(key, expected, actual)
    return f"{len(rows)} CS, {len(requests)} requests"


def pictures(run, events, log):
    from PIL import Image

    observed = {}
    for line in log.splitlines():
        if line.startswith("observed "):
            index, ok, inverted = map(int, line.split()[1:])
            observed[index] = (ok, inverted)
    shots = {}
    for line in run.read_text().splitlines():
        step = json.loads(line)
        if step.get("step") == "shot":
            shots[step["name"]] = run.parent / step["file"]
        elif step.get("step") == "mark" and step["name"].startswith("after-"):
            name = step["name"][6:]
            if name not in shots:
                continue
            number = step["panel_refreshes"]
            ok, inverted = observed.get(number, (0, 0))
            if not ok:
                raise ValueError(f"{name}: replay unavailable at refresh {number}")
            frame = events.with_suffix(f".replay.{number}").read_bytes()
            pixels = b"".join(frame[i:i + 99] for i in reversed(range(0, len(frame), 99)))
            if inverted:
                pixels = bytes(b ^ 255 for b in pixels)
            with Image.open(shots.pop(name)) as shot:
                if shot.size != (528, 792):
                    raise ValueError(f"{name}: unexpected panel geometry {shot.size}")
                expected = shot.transpose(Image.Transpose.TRANSPOSE).convert("1", dither=0)
                ledger.first_difference(name, expected.tobytes(), pixels)
    if shots:
        raise ValueError(f"unobserved shots: {list(shots)}")


def check(args, name, parts, root):
    cards = args.cards / name
    ledger.verify_card(cards / "input.img", {p: key for p, (key, _) in parts["seed"].items()})
    image = root / "work.img"
    subprocess.run(["cp", "-c", cards / "input.img", image], check=True)
    case, events = root / "samples", root / "events"
    run = args.batch / name / name / "run/run.jsonl"
    case.write_text(samples(run, args.samples / f"{name}.busy", parts["inputs"]))
    env = dict(os.environ, CRUST_SIM_HEAP_BYTES=str(args.heap))
    env.pop("CRUST_SIM_REPLAY", None)
    if args.replay:
        env["CRUST_SIM_REPLAY"] = "1"
    with (root / "log").open("w") as output:
        result = subprocess.run([args.tools / "probe", "settings", case, image, events],
                                env=env,
                                stdout=output, stderr=subprocess.PIPE, text=True)
    log = (root / "log").read_text()
    if result.returncode:
        raise ValueError(f"{name} exit {result.returncode}: {log[-200:]} {result.stderr}")
    report = compare(args.tools, events, log, parts["panel"])
    if args.replay:
        pictures(run, events, log)
    ledger.verify_card(image, parts["card"])
    subprocess.run(["cmp", image, cards / "card.img"], check=True)
    print(name, "complete", report, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("tools", "batch", "build", "cards", "samples"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--heap", type=int, required=True, help="DRAM budget in bytes")
    parser.add_argument("--replay", action="store_true", help="observe the displayed source under RenderGuard")
    parser.add_argument("names", nargs="+")
    args = parser.parse_args()
    for name, parts in ledger.records(args.batch, args.build, args.names):
        with tempfile.TemporaryDirectory() as work:
            check(args, name, parts, Path(work))


if __name__ == "__main__":
    main()
