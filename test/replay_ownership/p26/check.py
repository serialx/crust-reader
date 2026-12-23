"""Run the live toolbar receipt and its attempt loop through scripted refusals.

native.golden is the trace of the C++ receipt that the Rust recipe replaced. Its last line
digests the traces and arena bytes of every case.
"""
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition

DRIVER = ROOT / "rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs"
RECIPE = DRIVER.parent / "toolbar_bands/recipe.rs"
FLAGS = ["-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1",
         "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include"]


def rustc(*args):
    subprocess.run(["rustc", "--edition=2021", "-Dwarnings", *args], check=True, cwd=ROOT / "rust")


def run(work, recipe=None, driver=None, golden=True):
    (work / "driver.inc").write_text("impl EpubSession {\npub(super) " + definition(
        driver or DRIVER.read_text(), "unsafe fn prepare_toolbar(") + "\n}\n")
    for name in ("probe.rs", "device.rs", "driver.rs", "handles.rs"):
        text = (HERE / name).read_text().replace("../../../rust", str(ROOT / "rust"))
        (work / name).write_text(text)
    (work / "recipe.rs").write_text(recipe or RECIPE.read_text())
    # The device pointers must produce the same layout as the host handles.
    rustc("--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
          work / "device.rs", "-o", work / "libdevice.rmeta")
    library = work / "libprobe.a"
    rustc("--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "receipt"
    subprocess.run([os.environ.get("CXX", "c++"), *FLAGS, "-I", work, "-I", HERE, HERE / "Cases.cpp", library,
                    "-ldl", "-pthread", "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)
    if result.returncode:
        raise SystemExit(result.stderr)
    if golden:
        expected = (HERE / "native.golden").read_text().splitlines(True)
        actual = result.stdout.splitlines(True)
        if expected != actual:
            raise SystemExit("".join(unified_diff(expected, actual, "native.golden", "Rust")))
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        print(run(Path(directory).resolve()).splitlines()[-1])
