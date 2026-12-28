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


def samples(run, busy):
    steps = [json.loads(line) for line in run.read_text().splitlines()]
    steps = [step for step in steps if step.get("type") == "step"]
    if steps[0]["step"] not in ("ready", "wait-log") or not all(step["ok"] for step in steps):
        raise ValueError("expected a completed cold start")
    fields = dict(line.split(" ", 1) for line in BOOT.read_text().splitlines())
    # Preserve guest intervals relative to the first loop after power release.
    release = steps[0].get("fw_ms", steps[0].get("home_fw_ms"))
    zero = steps[0]["guest_ms"]
    contacts = []
    for previous, event in zip(steps, steps[1:]):
        if event["step"] == "press":
            tick = release + previous["guest_ms"] - zero
            mask = 1 << CONTACTS.index(event["key"])
            contacts.extend((tick, mask, tick + event["hold_ms"], 0))
        elif event["step"] not in ("wait-quiet", "shot", "heap", "mark", "hmp", "wait-log"):
            raise ValueError(f"unserved input {event['step']}")
    if contacts:
        fields["buttons"] += " " + " ".join(map(str, contacts))
    fields["until"] = str(release + steps[-1]["guest_ms"] - zero)
    fields["busy"] = busy.read_text().strip()
    return "".join(f"{k} {v}\n" for k, v in fields.items())


def compare(tools, events, log, panel, prefix):
    raw = subprocess.check_output([tools / "recorder", events])
    reset, data = raw.split(b"\n", 1)
    rows = [reset.decode(), *wire.host_rows(memoryview(data))]
    requests = [("full", "half", "fast")[int(line.split()[1])]
                for line in log.splitlines() if line.startswith("request ")]
    for key, actual in (("cs", rows), ("requests", requests)):
        expected = panel[key]
        if prefix:
            if not actual or len(actual) >= len(expected):
                raise ValueError(f"invalid prefix of {key}")
            expected = expected[:len(actual)]
        ledger.first_difference(key, expected, actual)
    return f"{len(rows)} CS, {len(requests)} requests"


def check(args, name, parts, root):
    cards = args.cards / name
    ledger.verify_card(cards / "input.img", {p: key for p, (key, _) in parts["seed"].items()})
    image = root / "work.img"
    subprocess.run(["cp", "-c", cards / "input.img", image], check=True)
    case, events = root / "samples", root / "events"
    run = args.batch / name / name / "run/run.jsonl"
    case.write_text(samples(run, args.samples / f"{name}.busy"))
    with (root / "log").open("w") as output:
        result = subprocess.run([args.tools / "probe", "settings", case, image, events],
                                env=dict(os.environ, CRUST_SIM_HEAP_BYTES=str(args.heap)),
                                stdout=output, stderr=subprocess.PIPE, text=True)
    log = (root / "log").read_text()
    if args.slot_stop:
        if result.returncode != 86 or "unserved Settings.recorded:" not in result.stderr:
            raise ValueError(f"expected the physical slot guard: {log[-200:]} {result.stderr}")
    elif result.returncode:
        raise ValueError(f"{name} exit {result.returncode}: {log[-200:]} {result.stderr}")
    report = compare(args.tools, events, log, parts["panel"], args.slot_stop)
    if not args.slot_stop:
        ledger.verify_card(image, parts["card"])
        subprocess.run(["cmp", image, cards / "card.img"], check=True)
    print(name, "prefix" if args.slot_stop else "complete", report, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("tools", "batch", "build", "cards", "samples"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--heap", type=int, required=True, help="DRAM budget in bytes")
    parser.add_argument("--slot-stop", action="store_true", help="require the narrow Settings slot refusal")
    parser.add_argument("names", nargs="+")
    args = parser.parse_args()
    for name, parts in ledger.records(args.batch, args.build, args.names):
        with tempfile.TemporaryDirectory() as work:
            check(args, name, parts, Path(work))


if __name__ == "__main__":
    main()
