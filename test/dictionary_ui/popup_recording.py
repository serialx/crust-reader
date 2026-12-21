"""Compare the live native recording calls with the Rust layout on identical measurements."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
COMPONENTS = ROOT / "src/components"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition


def generate(work):
    header = (COMPONENTS / "ListBandPresentation.h").read_text()
    source = (COMPONENTS / "ListBandPresentation.cpp").read_text()
    theme = (COMPONENTS / "themes/BaseTheme.cpp").read_text()
    ko = (COMPONENTS / "KOReaderBands.cpp").read_text()
    (work / "popup.inc").write_text(definition(header, "struct Popup {") + ";\n" +
                                    definition(header, "bool capturePopup("))
    (work / "ko.inc").write_text(definition(ko, "if (c.font == 4)"))
    parts = [definition(header, "class UiPlanMetrics {") + ";"]
    parts.extend(definition(theme, sig) for sig in (
        "Rect BaseTheme::popupBounds(", "void BaseTheme::paintPopup(", "Rect BaseTheme::paintPopupProgress("))
    start = source.index("constexpr size_t planArrayOverhead")
    parts.append(source[start:source.index(";", start) + 1])
    parts.append(definition(source, "size_t ListBandPresentation::planBytes("))
    parts.extend(definition(source, "bool ListBandPresentation::" + method + "(") for method in (
        "stamp", "recordList", "reservePopupPlans", "recordPopups", "restorePopups"))
    (work / "methods.inc").write_text("\n".join(parts))


def main():
    target = Path(sys.argv[1])
    with TemporaryDirectory() as temp:
        work = Path(temp)
        generate(work)
        native, check = work / "native", work / "check"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-I", work, "-I", ROOT / "src",
                        "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "PopupRecording.cpp",
                        "-o", native], check=True)
        subprocess.run(["rustc", "--edition=2021", HERE / "popup_recording.rs", "-L", target / "deps",
                        "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", check], check=True)
        trace = subprocess.check_output([native], timeout=10)
        subprocess.run([check], input=trace, check=True, timeout=10)


if __name__ == "__main__":
    main()
