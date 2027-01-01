"""Compare the real buffered guest to the product on display_trace's fake SPI bus.

Build display_trace/all in the regular host test tree first. Unlike the
C3-only panel_reference emulator cases this can cover the preview panels.
"""
import argparse
import hashlib
from itertools import zip_longest
import json
from pathlib import Path
import re
import subprocess
import tempfile

import build  # imports the host kit path also used by guest.translate
from guest import translate
from profiles import BOARDS

HERE = build.WORK
ROOT = build.ROOT
TRACE = ROOT / "test/display_trace"
SCRIPT = "begin\nclear 255\ndisplay 0\nclear 0\ndisplay 2\nsleep\n"
ALIASES = {"eego_a4": "a4", "metalio_eink4": "metalio"}
IDS = {"ssd1677": 0, "ssd2677": 0x104, "unknown": 0, "yrd": 1, "depg": 2, "opm": 3,
       "uc8179": 0x200, "ssd1683": 0, "uc8279c": 0}
IDS.update({f"uc8279-{v:02x}": 0x300 + v for v in [2, 3, 0x67, 0x68]})
ULTRA = ["ssd1677", "uc8179", "uc8279-02", "uc8279-03", "uc8279-67", "uc8279-68"]
TYPES = {"sticky": ["ssd1677", "ssd2677"], "x4pro": ULTRA, "x4c": ULTRA,
         "papermono": ["ssd1683"], "eego_a4": ["uc8279c"],
         "picco": ["yrd", "depg", "opm", "ssd2677", "unknown"]}


def events(trace, dc, a4_busy=None):
    polling = False
    refresh = False
    mode = None
    for line in trace.splitlines():
        if line.startswith(f"pin.write {dc} "):
            mode = int(line[-1])
        elif line.startswith("spi.txn.begin"):
            polling = False
            yield "begin"
        elif line == "spi.txn.end":
            yield "end"
        elif line.startswith("step "):
            yield line
        elif line.startswith("spi.bytes "):
            data = bytes.fromhex(line.partition("hex=")[2])
            if mode is None or len(data) != int(line.split()[1][2:]):
                raise ValueError("missing DC level or incomplete SPI payload")
            yield mode, data
        elif match := re.match(r"wait.begin (poll|refresh) polarity=(\d+)", line):
            # On UC X4 the refresh wait calls waitBusy internally
            # (EpdBus.cpp:466-474). Compare the outer driver calls.
            if not refresh:
                refresh = match[1] == "refresh"
                yield "wait", int(refresh) + 7, int(match[2])
        elif line.startswith("wait.end refresh"):
            refresh = False
        elif a4_busy is not None and line.startswith(f"pin.read {a4_busy} "):
            # EpdBus.cpp:334 waitActiveLow has no wait.begin event.
            # Count each BUSY polling interval between SPI transactions.
            if not polling:
                yield "wait", 7, 1
                polling = True
        elif line.startswith("wait "):
            yield "wait", *map(int, line.split()[1:])


def verify(expected, actual):
    step = None
    digest = hashlib.sha256()
    for n, (left, right) in enumerate(zip_longest(expected, actual)):
        if str(left).startswith("step "):
            step = left
        if left != right:
            raise ValueError(f"{step}, event {n}: {str(left)[:60]} != {str(right)[:60]}")
        digest.update(repr(right).encode())
    if step != "step sleep":
        raise ValueError("no state before sleep")
    return digest.hexdigest()


def runners(host, dst, name):
    sdk = host / "display_trace/sdk"
    label = ALIASES.get(name, name)
    reference = host / "display_trace" / f"display_trace_{label}_single"
    guest = dst / f"{name}-guest"
    archive, = (host / "xp-ffi-host-target").glob("*/release/libxp_ffi.a")
    bindings = host / ("display_trace/CMakeFiles/display_trace_metalio_single.dir/"
                       "__/cmake/xp_ffi_host.cpp.o")
    flags = ["c++", "-std=c++20", "-Wl,-dead_strip", "-DEINK_DISPLAY_SINGLE_BUFFER_MODE=1",
             *BOARDS[name].guest_flags(), f"-I{TRACE}/stubs", f"-I{TRACE}", f"-I{sdk}",
             f"-I{sdk}/include", f"-I{ROOT}/rust/crates/xp-ffi/include",
             f"-I{ROOT}/rust/crates/xp-display/include"]
    if name in ("onepage", "ws397"):
        # The default trace matrix omits these two SDK profiles. Build the
        # same product runner and stubs with their real board definitions.
        reference = dst / f"{name}-product"
        subprocess.run([*flags, f"-I{HERE}/tests", "-DARDUINO=1", "-DDISPLAY_TRACE_RUST_BACKEND=1",
                        "-Wl,-U,_freeink_board_epd_power", "-Wl,-U,_freeink_board_epd_reset",
                        TRACE / "DisplayTrace.cpp", TRACE / "Trace.cpp", TRACE / "UltraChipTrace.cpp",
                        sdk / "src/FreeInkDisplay.cpp", sdk / "src/bus/EpdBus.cpp",
                        sdk / "src/driver/RustPanelDriver.cpp", sdk / "src/driver/Ssd1677Probe.cpp",
                        bindings, archive, "-o", reference], check=True)
    subprocess.run([flags[0], f"-I{HERE}/guest/include", *flags[1:], f"-I{dst}", f"-I{HERE}/guest",
                    HERE / "tests/preview_panel.cpp", bindings, archive, "-o", guest], check=True)
    return reference, guest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path, help="configured host test build directory")
    parser.add_argument("profiles", nargs="*")
    args = parser.parse_args()
    wiring = json.loads((HERE / "wiring.json").read_text())
    failures = 0
    with tempfile.TemporaryDirectory() as tmp:
        dst = Path(tmp)
        script = dst / "steps"
        script.write_text(SCRIPT)
        header = ROOT / "lib/hal/HalDisplay.h"
        (dst / header.name).write_text(translate(header, header.read_text(), preview=True))
        for name in args.profiles or BOARDS:
            ref, guest = runners(args.host.resolve(), dst, name)
            for kind in TYPES.get(name, ["ssd1677"]):
                dc = wiring[name]["display.dc"]
                try:
                    expected = subprocess.check_output([ref, kind, script, "--full"], text=True)
                    actual = subprocess.check_output([guest, str(IDS[kind])], text=True)
                    busy = wiring[name]["display.busy"] if name == "eego_a4" else None
                    digest = verify(events(expected, dc, busy), events(actual, dc))
                    print(name, kind, digest, flush=True)
                except (ValueError, subprocess.CalledProcessError) as error:
                    print(name, kind, error, flush=True)
                    failures += 1
    if failures:
        raise SystemExit(f"{failures} panel comparison(s) failed")


if __name__ == "__main__":
    main()
