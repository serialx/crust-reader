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
sys.path.insert(0, str(ROOT / "test"))
from theme_oracle import popup_parent, theme


def generate(work):
    header = (COMPONENTS / "ListBandPresentation.h").read_text()
    source = (COMPONENTS / "ListBandPresentation.cpp").read_text()
    theme = (COMPONENTS / "themes/BaseTheme.cpp").read_text()
    ko = (COMPONENTS / "KOReaderBands.cpp").read_text()
    (work / "replay_receipt.inc").write_text(definition(header, "void replay(const Receipt&"))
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
        "stamp", "recordList", "reservePopupPlans", "recordPopups", "restorePopups", "prepareMessages"))
    (work / "methods.inc").write_text("\n".join(parts))


def replay_methods(work):
    labels = (COMPONENTS / "ReaderActionPresentation.h").read_text()
    action = (COMPONENTS / "ReaderActionPresentation.cpp").read_text()
    popup = (COMPONENTS / "PopupPresentation.cpp").read_text()
    epub = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    # Expose the snapshot and saved operands for assertions. Keep the production methods intact.
    overlay = definition(popup, "class PopupPresentation final").replace(
        "class PopupPresentation final", "struct PopupPresentation final")
    parts = [
        definition(labels, "struct ReaderActionLabels {") + ";",
        definition(labels, "struct ReaderActionPresentation {") + ";",
        definition(action, "Frame::Popup message("),
        definition(action, "bool ReaderActionPresentation::prepare("),
        definition(action, "struct ReaderActionPresentation::Active {") + ";",
        definition(action, "struct ReaderActionPresentation::Detached {") + ";",
        definition(action, "bool ReaderActionPresentation::replay("),
        definition(epub, "struct ToolbarPlan {") + ";",
        overlay + ";",
        definition(popup, "bool restorePopupUnderlay("),
    ]
    (work / "replay.inc").write_text("\n".join(parts))


def main():
    target = Path(sys.argv[1])
    with TemporaryDirectory() as temp:
        work = Path(temp)
        generate(work)
        replay_methods(work)
        listing = (COMPONENTS / "ListBandPresentation.cpp").read_text()
        (work / "feed.inc").write_text(definition(listing, "uint32_t ListBandPresentation::feed("))

        def run(source, base):
            (work / "entry.inc").write_text(definition(base, 'extern "C" bool xp_native_popup_band('))
            signatures = ["bool ListBandPresentation::" + method + "(" for method in
                          ("prepareWhite", "showWhitePopup", "submitPopup", "install")]
            signatures.append("ListBandPresentation::~ListBandPresentation(")
            (work / "white.inc").write_text("\n".join(definition(source, sig) for sig in signatures))
            native = work / "native"
            subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-I", work, "-I", ROOT / "src",
                            "-I", ROOT / "lib/GfxRenderer", "-DFREEINK_DEVICE_X3=1", "-DWHITE_FEED_TEST",
                            "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "PopupRecording.cpp",
                            "-o", native], check=True)
            result = subprocess.run([native], capture_output=True, timeout=10)
            if result.returncode:
                sys.stderr.buffer.write(result.stderr)
                result.check_returncode()
            return result.stdout, result.stderr

        expected = run(popup_parent(), theme("BaseTheme.cpp"))
        actual = run((COMPONENTS / "ListBandPresentation.cpp").read_text(),
                     (COMPONENTS / "themes/BaseTheme.cpp").read_text())
        assert actual == expected, "popup recording or white submission changed"
        check = work / "check"
        subprocess.run(["rustc", "--edition=2021", HERE / "popup_recording.rs", "-L", target / "deps",
                        "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", check], check=True)
        subprocess.run([check], input=actual[0], check=True, timeout=10)


if __name__ == "__main__":
    main()
