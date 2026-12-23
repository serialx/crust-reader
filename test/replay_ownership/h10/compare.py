"""Compare live C3 capture decisions and the host Rust implementation to the H10 parent."""
from difflib import unified_diff
from pathlib import Path
from subprocess import DEVNULL, run
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
sys.path.insert(0, str(HERE.parent / "h3"))
from extract import definition
from check import steps


def methods(src):
    components = src / "components"
    for name, signatures in (
        ("themes/BaseTheme.h", ["struct HeaderSample {"]),
        ("StatusPreviewSample.h", ["struct StatusPreviewSample {"]),
        ("../MappedInputManager.cpp", ["MappedInputManager::Labels MappedInputManager::mapLabels(",
                                      "MappedInputManager::Labels MappedInputManager::mapFrontLabels("]),
        ("PreparedHeader.cpp", ["void PreparedHeader::capture(", "void text(fui::Rect"]),
        ("ScreenHeaderBands.cpp", ["const HeaderSample& ListBandPresentation::headerSample(",
                                   "bool ListBandPresentation::screenHeader(",
                                   "bool ListBandPresentation::captureHeader("]),
        ("ListBandChrome.cpp", ["bool ListBandPresentation::footer("]),
        ("StatusPreviewBands.cpp", ["const char* previewTitle(", "XpUiCommand captionCommand(",
                                    "bool ListBandPresentation::statusPreview(",
                                    "void ListBandPresentation::sampleStatus(", "bool freezeStatusPreview("]),
        ("../activities/RustActivityAdapter.cpp", ["bool RustActivityAdapter::preparePaintedList("]),
    ):
        source = (components / name).read_text()
        for signature in signatures:
            body = definition(source, signature)
            if signature.startswith("struct "):
                body += ";"
            if signature.startswith("void text("):
                body = "struct HomeHeaderTarget : RecordingUiTarget {\n" + (
                    "const GfxRenderer& gfx; const char* title; XpUiCommand* saved;\n"
                    "HomeHeaderTarget(const GfxRenderer& g, const char* t, XpUiCommand* s)"
                    " : gfx(g), title(t), saved(s) {}\n") + body + "\n};"
            if "preparePaintedList" in signature:
                # Only the target checks the 32-bit receipt and pointer sizes.
                body = body.replace("static_assert(", "static_assert(sizeof(void*) == 8 || ")
            yield body


def capture(build, src=ROOT / "src"):
    types, sample, *bodies = methods(src)
    (build / "samples.inc").write_text(types + "\n" + sample)
    (build / "methods.inc").write_text("\n".join(bodies))
    rustc = ["rustc", "--edition=2021", "-Dwarnings"]
    lib = build / "loans.a"
    run([*rustc, "--crate-type=staticlib", "-Cpanic=abort", HERE.parent / "h4/probe.rs",
         "-o", lib], check=True)
    native = build / "native"
    run(["c++", "-std=c++20", "-I", ROOT / "rust/crates/xp-ffi/include",
         "-I", ROOT / "lib/GfxRenderer", "-I", build, HERE / "Capture.cpp", lib,
         "-o", native], check=True)
    run([native, "rectangles"], stdout=DEVNULL, check=True, timeout=15)
    return trace(native)


def trace(exe):
    path = exe.with_suffix(".trace")
    with path.open("wb") as output:
        run([exe], stdout=output, check=True, timeout=15)
    return path


def compare(path):
    parent = HERE / "parent.txt"
    expected, actual = list(steps(parent)), list(steps(path))
    if actual != expected:
        # An invalid title cut can split a UTF-8 character. Keep the bad bytes visible.
        before = parent.read_text(encoding="utf-8").splitlines(True)
        after = path.read_text(encoding="utf-8", errors="backslashreplace").splitlines(True)
        raise SystemExit("".join(unified_diff(before, after, "5111c231b", path.name)))
    print(f"{path.name} matched {len(actual)} capture and replay cases")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        build = Path(tmp)
        compare(capture(build))
        run(["rustc", "--edition=2021", "-Dwarnings", HERE / "probe.rs", "-o", build / "rust"], check=True)
        compare(trace(build / "rust"))
