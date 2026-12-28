"""Compare actual CS bytes through panel start, then check the recorded splash separately."""
from pathlib import Path
import subprocess
import sys
import zlib

from card import CASE

ROOT = Path(__file__).resolve().parents[3]
REFERENCE = ROOT / "test/reference"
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


def corrupt(data, index):
    # Flip a payload byte, leaving the D/C bit and length untouched.
    pos = 0
    for _ in range(index):
        pos += 4 + int.from_bytes(data[pos:pos + 4], "little")
    size = int.from_bytes(data[pos:pos + 4], "little")
    changed = bytearray(data)
    changed[pos + 4 + size - 1] ^= 1
    return changed


def must_reject(check, data, index, row):
    try:
        check(corrupt(data, index))
    except ValueError as error:
        if str(error).startswith(f"panel row {row}:"):
            print(f"changed byte rejected at panel row {row}")
            return
        raise
    raise ValueError(f"accepted corrupt panel row {row}")


def check(exe, events):
    reset, data = subprocess.check_output([exe, events]).split(b"\n", 1)

    def start(raw):
        compare([reset.decode(), *host_rows(raw)], 1, 41)

    start(data)
    must_reject(start, data, 3, 5)
    print("panel rows 1 to 41 from continuous run")

    def splash(raw):
        compare(list(host_rows(raw))[38:51], 42, 54)

    frame = zlib.decompress((CASE / "splash.z").read_bytes())
    data = subprocess.check_output([exe], input=frame)
    splash(data)
    must_reject(splash, data, 39, 43)
    print("panel rows 42 to 54 from recorded picture, not from the continuous run")
