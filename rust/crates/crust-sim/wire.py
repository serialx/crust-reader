"""Compare the complete X3 trace, the first Home plane and the published picture."""
from pathlib import Path
import subprocess
import sys
import zlib

from card import CASE
from recording_root import ROOT as RECORDING_ROOT

ROOT = Path(__file__).resolve().parents[3]
REFERENCE = RECORDING_ROOT / "test/reference"
sys.path.insert(0, str(REFERENCE))
from panel import host_rows


def build(out):
    lib = out / "libxp_display.rlib"
    exe = out / "recorder"
    rustc = ["rustc", "--edition", "2021"]
    subprocess.run([*rustc, "--crate-type", "lib", "--crate-name", "xp_display",
                    "--cfg", 'feature="uc8253"', ROOT / "rust/crates/xp-display/src/lib.rs",
                    "-o", lib], check=True)
    subprocess.run([*rustc, REFERENCE / "bus.rs", "--extern", f"xp_display={lib}",
                    "-o", exe], check=True)
    return exe


def compare(rows, first, last):
    expected = (CASE / "wire").read_text().splitlines()[first - 1:last]
    if len(rows) != last - first + 1 or len(rows) != len(expected):
        raise ValueError(f"expected rows {first} to {last}, received {len(rows)}")
    for i, (actual, guest) in enumerate(zip(rows, expected), first):
        if actual != guest:
            raise ValueError(f"panel row {i}: {actual} differs from {guest}")


def interval(data, row):
    # Reset is row one. All other rows are length-prefixed D/C and byte pairs.
    pos = 0
    for _ in range(row - 2):
        pos += 4 + int.from_bytes(data[pos:pos + 4], "little")
    return pos + 4, pos + 4 + int.from_bytes(data[pos:pos + 4], "little")


def rejects(check, data, pos, reason):
    changed = bytearray(data)
    changed[pos] ^= 1
    try:
        check(changed)
    except ValueError as error:
        if str(error).startswith(reason):
            print(f"changed byte rejected at {reason}")
            return
        raise
    raise ValueError(f"accepted corrupt {reason}")


def check(exe, events, replay):
    reset, data = subprocess.check_output([exe, events]).split(b"\n", 1)

    def transactions(raw):
        rows = [reset.decode(), *host_rows(raw)]
        compare(rows[:81], 1, 81)
        compare(rows, 1, 108)
        if [i for i, row in enumerate(rows, 1) if row.startswith("12 1 ")] != [54, 66, 81, 93, 105]:
            raise ValueError("unexpected refreshes")

    transactions(data)
    for row in (5, 52, 80, 107):
        _, end = interval(data, row)
        rejects(transactions, data, end - 1, f"panel row {row}:")

    start, end = interval(data, 80)
    pixels = data[start + 1:end:2]
    shot = zlib.decompress((CASE / "home.z").read_bytes())

    def picture(frame):
        if frame != shot or len(frame) != 99 * 528:
            raise ValueError("settled Home differs")

    picture(pixels)
    rejects(picture, pixels, 0, "settled Home")
    # Replay visits ascending native rows. X3 transmits the bottom row first.
    picture(b"".join(replay[i:i + 99] for i in reversed(range(0, len(replay), 99))))
    print("panel rows 1–81 and 1–108, five refreshes, Home plane, replay and shot matched")
