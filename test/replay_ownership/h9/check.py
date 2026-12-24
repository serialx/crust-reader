"""Compare sleep ownership against the last native C3 path and the parent trace."""
from difflib import unified_diff
from hashlib import sha256
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SOURCE = HERE.parent / "reference/recorder/components"
# Ordered events from SleepListSource at 972dddd05, including allocation refusals.
PARENT = "165c82747ce2fdf2d367d29e2b34f9418008d66bfa068b09719a8b75cf382678"
sys.path[:0] = [str(ROOT / "test"), str(ROOT / "test/reader_lifecycle")]
from rust_host import cxx_command, rustc_cxx_link_args
from test_popup_resource import definition


def build(work, harness=HERE, source=SOURCE):
    header = (source / "SleepListSource.h").read_text()
    body = (source / "SleepListSource.cpp").read_text()
    listing = (source / "ListBandPresentation.h").read_text()
    (work / "receipt.inc").write_text("\n".join(
        definition(listing, name) + ";" for name in ("struct Popup {", "struct Receipt {")))
    (work / "sleep.inc").write_text(
        header[header.index("struct SleepListLeaf {"):header.rindex("#endif")] +
        body[body.index("namespace {"):body.rindex("#endif")])
    obj = work / "sleep.o"
    subprocess.run([*cxx_command(), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", source.parent, "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", work,
                    "-c", harness / "Reference.cpp", "-o", obj], check=True)
    exe = work / "probe"
    subprocess.run(["rustc", "--edition=2021", "--cfg", "x3", "-Dwarnings", harness / "probe.rs",
                    *rustc_cxx_link_args(obj), "-o", exe], check=True)
    return exe


def check(exe):
    native, rust = [subprocess.check_output([exe, mode], timeout=10, text=True)
                    for mode in ("native", "rust")]
    if native != rust:
        raise SystemExit("".join(unified_diff(native.splitlines(True), rust.splitlines(True),
                                              "SleepListSource", "Rust")))
    if sha256(native.encode()).hexdigest() != PARENT:
        raise SystemExit("sleep trace changed from 972dddd05")
    print(f"Matched {native.count('case ')} sleep cases and {len(native.splitlines())} trace lines")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        check(build(Path(directory)))
