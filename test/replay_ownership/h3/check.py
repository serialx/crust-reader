"""Compare the live C3 panel controllers with the ordered traces from 3de103838."""

from difflib import unified_diff
from hashlib import sha256
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
RUST = HERE.parents[2] / "rust"
FEATURES = ("uc8253", "uc8279-x3", "uc8179", "uc8279-x4", "ssd1677", "ssd1677-resident")


def capture(build, source=RUST / "crates/xp-display/src"):
    """Return the raw line trace for comparison or inspection, one @ marker per step."""
    lib = build / "libxp_display.rlib"
    exe = build / "wire"
    rustc = ["rustc", "--edition=2021"]
    flags = [arg for name in FEATURES for arg in ("--cfg", f'feature="{name}"')]
    library = [*rustc, "--crate-name=xp_display", "--crate-type=rlib", *flags]
    subprocess.run([*library, source / "lib.rs", "-o", lib], cwd=RUST, check=True)
    subprocess.run(
        [*rustc, HERE / "wire.rs", "--extern", f"xp_display={lib}", "-o", exe],
        cwd=RUST,
        check=True,
    )
    trace = build / "trace"
    with trace.open("wb") as output:
        subprocess.run([exe], stdout=output, check=True, timeout=30)
    return trace


def steps(trace):
    with trace.open("rb") as stream:
        events = []
        for line in stream:
            if line.startswith(b"@") and events:
                yield events
                events = []
            events.append(line)
        if events:
            yield events


def summarize(trace):
    # Hash every line including paint coordinates, bytes, waits and CS boundaries.
    # The diagnostic counts include commands and register data as well as pixels.
    yield "# controller/step bands wire-bytes CS-intervals refreshes sha256\n"
    for events in steps(trace):
        step = events[0][1:].decode().strip()
        trigger = b"cmd 20\n" if step.startswith("ssd1677") else b"cmd 12\n"
        bands = size = intervals = refreshes = 0
        digest = sha256()
        for line in events:
            digest.update(line)
            kind = line.partition(b" ")[0].strip()
            bands += kind == b"paint"
            refreshes += line == trigger
            intervals += kind in (b"cmd", b"data", b"combined", b"span", b"select")
            if kind in (b"write", b"span"):
                size += int(line.split(b" ", 2)[1])
            elif kind == b"combined":
                size += 1 + int(line.split(b" ", 3)[2])
            elif kind in (b"cmd", b"data", b"txn-cmd", b"txn-data"):
                size += 1
        yield f"{step} {bands} {size} {intervals} {refreshes} {digest.hexdigest()}\n"


def check(trace):
    expected = (HERE / "wire.golden").read_text().splitlines(keepends=True)
    actual = list(summarize(trace))
    if actual != expected:
        raise SystemExit("".join(unified_diff(expected, actual, "3de103838", "live")))
    print(f"Matched {len(actual) - 1} ordered C3 replay steps")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        check(capture(Path(tmp)))
