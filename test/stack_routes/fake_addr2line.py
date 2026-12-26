#!/usr/bin/env python3
"""Seeded negative control for the stack audit. Delegate to the real GNU tool."""
import json
import math
import os
from pathlib import Path
import random
import re
import subprocess
import sys


def drop(text, rng):
    """Drop inner frames but keep the true PC location, as in the GNU traces."""
    records = re.split(r"(?=^0x[0-9a-f]+$)", text, flags=re.M)[1:]
    rows = [record.splitlines() for record in records]
    eligible = [i for i, row in enumerate(rows) if len(row) >= 5]
    # Two percent of all PCs in a large batch. Small batches can have
    # just one inlined call, so sample each of those independently.
    if len(rows) >= 100:
        selected = rng.sample(eligible, min(len(eligible), math.ceil(len(rows) * 0.02)))
    else:
        selected = [i for i in eligible if rng.random() < 0.05]
    for i in selected:
        pc, _, line, *outer = rows[i]
        start = 2 * rng.randrange(len(outer) // 2)
        rows[i] = [pc, outer[start], line, *outer[start + 2:]]
    return rows, [rows[i][0] for i in selected]


def main(args):
    tool = os.environ["AUDIT_REAL_ADDR2LINE"]
    if not any("i" in a for a in args if a.startswith("-") and not a.startswith("--")):
        os.execv(tool, [tool, *args])
    addressed = any("a" in a for a in args if a.startswith("-"))
    text = subprocess.check_output([tool, "-a", *args], text=True)
    log = Path(os.environ["AUDIT_FAULT_LOG"])
    seed = int(os.environ["AUDIT_FAULT_SEED"])
    index = len(log.read_text().splitlines()) if log.exists() else 0
    rows, changed = drop(text, random.Random((seed << 32) + index))
    if os.environ.get("AUDIT_WRONG_LINE") and index == 1:
        rows[0][2] = "wrong.rs:1"
    with log.open("a") as stream:
        print(json.dumps(dict(seed=seed, process=index, count=len(rows), changed=changed)), file=stream)
    for row in rows:
        print(*row[0 if addressed else 1:], sep="\n")


if __name__ == "__main__":
    main(sys.argv[1:])
