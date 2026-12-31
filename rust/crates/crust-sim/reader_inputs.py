"""Compare shaping and progress decisions that the final card alone cannot show."""
import json
import re

import ledger

FACE = re.compile(r"Face ready at (\d+)/64 ppem: (\d+) glyphs, shared by (\d+),")
MISSING = "[XTC] Failed to open file for reading: "


def shaping(console, trace):
    expected = []
    for line in console:
        if "[SHAPE]" in line:
            match = FACE.search(line)
            if not match:
                raise ValueError(f"unexpected chip shaping event: {line}")
            expected.append(match.groups())
    if not expected:
        raise ValueError("missing recorded shaping events")

    actual = []
    live = set()
    mapped = False
    for line in trace:
        if not line.startswith("shape "):
            continue
        _, event, *values = line.split()
        if event == "face":
            actual.append(tuple(values))
        elif event == "map" and len(values) == 1 and values[0] not in live:
            live.add(values[0])
            mapped = True
        elif event == "unmap" and len(values) == 1 and values[0] in live:
            live.remove(values[0])
        else:
            raise ValueError(f"unexpected shaping event: {line}")
    if not mapped or live:
        raise ValueError(f"missing or unbalanced shaping mappings: {sorted(live)}")
    ledger.first_difference("shaping event", expected, actual)


def progress(console, trace):
    # The damaged fixture starts without progress. A successful prefix read
    # could be hidden by rewriting progress.bin on the next page turn.
    paths = [line.partition(MISSING)[2] for line in console if MISSING in line and line.endswith("/progress.bin")]
    if len(paths) != 1:
        raise ValueError("expected one missing XTC progress file on chip")
    ledger.first_difference("XTC progress prefix", ["progress missing " + paths[0]],
                            [line for line in trace if line.startswith("progress ")])


def firmware(console, trace):
    prefix = "[FLASH] validate: "
    expected = [line.partition(prefix)[2] for line in console if prefix in line]
    ledger.first_difference("recorded firmware refusal", ["too small: 12"], expected)
    actual = [line.removeprefix("validate: ") for line in trace if line.startswith("validate: ")]
    ledger.first_difference("firmware refusal", expected, actual)


def check(name, run, log):
    if name.endswith(("-indic-large-font", "-indic-deep", "-indic-nested", "-indic-font", "-indic-list")):
        compare = shaping
    elif name.endswith("-firmware-error"):
        compare = firmware
    elif name.endswith("-xtc-damaged"):
        compare = progress
    else:
        return
    console = (json.loads(line).get("line", "") for line in (run / "console.jsonl").read_text().splitlines())
    compare(console, log.read_text().splitlines())
