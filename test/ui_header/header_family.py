"""Freeze the ordered pixel and hit records of the 886f5c9b0 header family."""
from collections import Counter
import hashlib
import subprocess
import sys


GOLDEN = {
    792: "b5232e04c0ce4ddc4dcc4795ea6a312f52e1ea47b2c5e3fefdbd93d8d5ebbec0",
    800: "e78a16ed8ea70e2dc129b3407fd1fcde371b21aa7b1ac42663eb8c9d7feadaa3",
}


def check(width, records):
    counts = Counter(row.split()[0] for row in records.decode("ascii").splitlines())
    if counts != Counter(active=256, sleep=256, title=64, battery=2304):
        raise ValueError(f"Unexpected {width} header cases {counts}")
    if hashlib.sha256(records).hexdigest() != GOLDEN[width]:
        raise ValueError(f"Changed pixels or controls on panel {width}")


def main(binary):
    for width in GOLDEN:
        records = subprocess.check_output([binary, "header-family", str(width)])
        check(width, records)
        changed = bytearray(records)
        changed[8] ^= 1
        try:
            check(width, changed)
        except ValueError:
            continue
        raise AssertionError("Missed changed header record")


if __name__ == "__main__":
    main(sys.argv[1])
