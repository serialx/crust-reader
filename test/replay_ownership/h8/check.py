"""Compare each transaction to live list methods and the frozen parent trace."""
from difflib import unified_diff
from hashlib import sha256
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SRC = ROOT / "src/components"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once  # noqa: E402
sys.path.insert(0, str(HERE.parent / "popup"))
from library import lending  # noqa: E402

# Native stdout for cases.txt on the 64-bit host, including array charges.
PARENT = "38922e901ffd64aed33b85774c29b897f3e45715130d476346a8110771764c2b"


def extract(work, source):
    header = (source / "ListBandPresentation.h").read_text()
    listing = (source / "ListBandPresentation.cpp").read_text()
    chrome = (source / "ListBandChrome.cpp").read_text()
    # Expose the working frame for setup and prefix observations.
    frame = definition(header, "class ListBandPresentation {")
    parts = [definition(header, "class UiPlanMetrics {") + ";",
             replace_once(frame, " private:", " public:") + ";"]
    start = listing.index("constexpr size_t planArrayOverhead")
    parts.append(listing[start:listing.index(";", start) + 1])
    parts.extend(definition(listing, name) + (";" if name.startswith("struct") else "") for name in (
        "uint32_t digest(", "ListBandPresentation::ListBandPresentation(", "ListBandPresentation::~ListBandPresentation(",
        "struct ListBandPresentation::Frozen {", "size_t ListBandPresentation::planBytes(",
        "uint32_t ListBandPresentation::feed(", "uint32_t ListBandPresentation::previousProgress("))
    parts.append(lending(listing))
    for name in ("releaseDetachedRows", "deliver", "reservePopupPlans", "capturePopup",
                 "paintRows", "restorePopups", "submitPopup", "operationSignature", "checkPixels",
                 "reproducesOriginal", "install", "progressWindow"):
        body = definition(listing, f"bool ListBandPresentation::{name}(")
        if name == "reservePopupPlans":
            body = replace_once(body, "makeUniqueNoThrow<OwnedPlan[]>", "slots<OwnedPlan[]>")
        if name == "capturePopup":
            parts.append(definition(listing, "struct RustRecording {") + ";\nextern \"C\" XpUiPlan* xp_popup_record(const RustRecording* request);")
        parts.append(body)
    parts.extend(definition(chrome, sig) for sig in (
        "uint32_t ListBandPresentation::homePlanSignature(", "void ListBandPresentation::setWindow(",
        "bool ListBandPresentation::listWindow(", "void ListBandPresentation::homeWindow("))
    (work / "methods.inc").write_text("\n".join(parts))
    (work / "rollback.inc").write_text(definition(chrome, 'extern "C" void xp_native_home_restore_cover_underlay('))


def run(work, harness=HERE, source=SRC):
    extract(work, source)
    rustc = ["rustc", "--edition=2021", "--cfg", "x3"]
    loans = work / "loans.a"
    subprocess.run([*rustc, "--crate-type=staticlib", "-Cpanic=abort", HERE.parent / "h4/probe.rs",
                    "-o", loans], check=True)
    native = work / "native"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1",
                    "-DFREEINK_DEVICE_X4=1", "-DCONFIG_IDF_TARGET_ESP32C3=1", "-DFREEINK_BAND_ONLY=1",
                    "-I", work, "-I", harness, "-I", source, "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", harness / "Reference.cpp", loans,
                    "-ldl", "-pthread", "-o", native], check=True)
    rust = work / "rust"
    libs = []
    for name, path in (("xp_display", ROOT / "rust/crates/xp-display/src/lib.rs"),
                       ("collector", HERE.parent / "h5/collector.rs")):
        lib = work / f"lib{name}.rlib"
        flags = ["--cfg", 'feature="ssd1677"', "--cfg", 'feature="ssd1677-resident"'] if name == "xp_display" else []
        subprocess.run([*rustc, *flags, "--crate-type=rlib", "--crate-name", name, path, "-o", lib], check=True)
        libs += ["--extern", f"{name}={lib}"]
    subprocess.run([*rustc, *libs, harness / "probe.rs", "-o", rust], check=True)
    cases = (harness / "cases.txt").read_bytes()
    expected, actual = [subprocess.check_output([exe], input=cases, timeout=15) for exe in (native, rust)]
    if expected != actual:
        raise SystemExit("".join(unified_diff(expected.decode().splitlines(True), actual.decode().splitlines(True),
                                              "ListBandPresentation", "Rust")))
    digest = sha256(expected).hexdigest()
    if digest != PARENT:
        raise SystemExit(f"List trace changed from 972dddd05: {digest}")
    print(f"Matched {len(expected.splitlines())} list operations")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(directory))
