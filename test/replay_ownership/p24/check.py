"""Run the panel passes and composed frames of the image viewer and compare them with the native owner.

The scripted world and the viewer session come from p23. This row adds the shipping list frame
and popup entry, and a panel that reads planes and makes mistakes. native.golden is the trace
of the native owner before Rust took over.
"""
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p23 import check as p23
from p23.check import definition, replace_once  # noqa: E402
sys.path.insert(0, str(HERE.parent / "popup"))
from library import lending  # noqa: E402

P23 = p23.HERE
METHODS = ("releaseDetachedRows", "deliver", "prepare", "collect", "recordList", "freezeResources", "paintRows",
           "prepareRaster", "prepareWhite", "stamp", "reservePopupPlans", "capturePopup", "restorePopups",
           "submitPopup", "operationSignature", "checkPixels", "install")


def frame(edit, *more):
    """The list frame with METHODS. `more` names further definitions of ListBandPresentation.cpp."""
    listing = edit(ROOT / "src/components/ListBandPresentation.cpp")
    header = edit(ROOT / "src/components/ListBandPresentation.h")
    charge = listing.index("constexpr size_t planArrayOverhead")
    parts = [definition(header, "class UiPlanMetrics {") + ";",
             replace_once(definition(header, "class ListBandPresentation {"), " private:", " public:") + ";",
             listing[charge:listing.index(";", charge) + 1]]
    parts += [definition(listing, name) for name in (
        "uint32_t digest(", "ListBandPresentation::ListBandPresentation(",
        "ListBandPresentation::~ListBandPresentation(",
        "size_t ListBandPresentation::planBytes(", "uint32_t ListBandPresentation::feed(")]
    parts.insert(5, definition(listing, "struct ListBandPresentation::Frozen {") + ";")
    parts += [definition(listing, "struct RustRecording {") + ";",
              'extern "C" XpUiPlan* xp_popup_record(const RustRecording* request);', lending(listing)]
    parts += [definition(listing, f"bool ListBandPresentation::{name}(") for name in METHODS]
    parts += [definition(listing, signature) for signature in more]
    return replace_once("\n".join(parts), "makeUniqueNoThrow<OwnedPlan[]>(length)", "planSlots<OwnedPlan[]>(length)") + "\n"


def extract(work, edits):
    def edit(path):
        text = path.read_text()
        for name, before, after in edits:
            if name == path.name:
                text = replace_once(text, before, after)
        return text

    p23.extract(work, edits)
    app = work / "app"
    text = replace_once((app / "viewer.rs").read_text(),
                        "bands::diagnostic(loan, &Default::default(), &Default::default())",
                        "bands::diagnostic(loan, &*p24_scene(id, flags), &*p24_paint())")
    (app / "viewer.rs").write_text(replace_once(
        text, "    fn p23_diagnostic() -> bool;\n",
        "    fn p23_diagnostic() -> bool;\n"
        "    fn p24_scene(id: u16, flags: u8) -> *const xp_ui::ffi::SceneView;\n"
        "    fn p24_paint() -> *const xp_ui::ffi::Paint;\n"))
    source = ROOT / "rust/crates/xp-ffi/src/display/source.rs"
    (work / "c3.rs").write_text((HERE / "c3.rs").read_text().replace("SOURCE", str(source)))
    (work / "frame.inc").write_text(frame(edit))
    theme = edit(ROOT / "src/components/themes/BaseTheme.cpp")
    (work / "popup.inc").write_text(
        "static void refreshPopup(const GfxRenderer& renderer) { renderer.displayBuffer(HalDisplay::FAST_REFRESH); }\n"
        + "static " + definition(theme, "bool drawSourcePopup(") + "\n"
        + definition(theme, 'extern "C" bool xp_native_popup_band(') + "\n")


def run(work, edits=()):
    extract(work, edits)
    p23.rustc("-Dwarnings", "--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
              work / "c3.rs", "-o", work / "libc3.rmeta")
    library = work / "libprobe.a"
    p23.rustc("--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "passes"
    subprocess.run([os.environ.get("CXX", "c++"), *p23.FLAGS, "-O3", "-DVIEWER_PASSES",
                    "-I", work, "-I", HERE, "-I", P23, "-I", ROOT / "src/components", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "rust/crates/xp-ffi/include", P23 / "Native.cpp", library, "-ldl", "-pthread",
                    "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=180)
    if result.returncode:
        raise SystemExit(result.stderr or f"exit {result.returncode}")
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        output = run(Path(directory).resolve())
    expected = (HERE / "native.golden").read_text()
    if output != expected:
        raise SystemExit("".join(unified_diff(expected.splitlines(True), output.splitlines(True), "native.golden", "Rust")))
    print(output.splitlines()[-1])
