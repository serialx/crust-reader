"""Compare the native recording calls with the Rust layout on identical measurements.

The native recorder, the native popup layer and the KOReader footer are their last revision, in replay_ownership/reference.
"""
import os
import re
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
COMPONENTS = ROOT / "src/components"
RECORDER = ROOT / "test/replay_ownership/reference/recorder/components"
REFERENCE = ROOT / "test/replay_ownership/reference"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition
sys.path.insert(0, str(ROOT / "test"))
from theme_oracle import popup_parent, theme


def generate(work):
    header = (RECORDER / "ListBandPresentation.h").read_text()
    source = (RECORDER / "ListBandPresentation.cpp").read_text()
    theme = (COMPONENTS / "themes/BaseTheme.cpp").read_text()
    (work / "replay_receipt.inc").write_text(definition(header, "void replay(const Receipt&"))
    (work / "popup.inc").write_text(definition(header, "struct Popup {") + ";\n")
    (work / "ko.inc").write_text((REFERENCE / "KOReaderFooter.inc").read_text())
    parts = [definition((COMPONENTS / "UiPlanMetrics.h").read_text(), "class UiPlanMetrics {") + ";"]
    parts.extend(definition(theme, sig) for sig in (
        "Rect BaseTheme::popupBounds(", "void BaseTheme::paintPopup(", "Rect BaseTheme::paintPopupProgress("))
    start = source.index("constexpr size_t planArrayOverhead")
    parts.append(source[start:source.index(";", start) + 1])
    parts.append(definition(source, "size_t ListBandPresentation::planBytes("))
    parts.extend(definition(source, "bool ListBandPresentation::" + method + "(") for method in (
        "stamp", "recordList", "reservePopupPlans", "capturePopup", "restorePopups"))
    parts.insert(-2, definition(source, "struct RustRecording {") +
                 ";\nextern \"C\" XpUiPlan* xp_popup_record(const RustRecording* request);")
    parts.append((REFERENCE / "PopupRecord.inc").read_text())
    (work / "methods.inc").write_text("\n".join(parts))


def replay_methods(work):
    labels = (REFERENCE / "ReaderActionPresentation.h").read_text()
    action = (REFERENCE / "ReaderActionPresentation.cpp").read_text()
    popup = (REFERENCE / "PopupPresentation.cpp").read_text()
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
        overlay + ";",
        definition((COMPONENTS / "PopupPresentation.cpp").read_text(), "bool restorePopupUnderlay("),
    ]
    (work / "replay.inc").write_text("\n".join(parts))


def check_notice(work, target, expected):
    # Compile the live band-only paths with the same measured inputs and
    # admission outcomes as the native fixture. Leave the mixed path above.
    app = ROOT / "rust/crates/xp-ffi/src/app"
    popup = (app / "popup.rs").read_text()
    white = (app / "epub/option_popup/white.rs").read_text()
    (work / "popup_notice.inc").write_text("\n".join(definition(popup, sig) for sig in (
        "pub(super) unsafe fn white_popup(", "pub(super) unsafe fn measure_notice(")))
    reader = (app / "epub/book_render.rs").read_text()
    error = definition(reader, "fn book_error(")
    body = error[error.index("self.book_clear(access);"):error.index("self.model(|state| state.auto_turn")]
    # Compile the shipping branch with the same physical mocks as Clippings.
    methods, draw = [], ""
    overlay = (app / "scene/overlay.rs").read_text()
    layer = ""
    if "unsafe fn chapter_error(" in overlay:
        # Exercise the producer, the shared recording loop and the publication after refresh.
        layer = (HERE / "chapter_layer.rs").read_text()
        layer += "\n".join(definition(overlay, sig) for sig in (
            "struct Item {", "unsafe fn draw(", "unsafe fn chapter_back(", "pub(in crate::app) unsafe fn chapter_error("))
        layer = layer.replace("translate(label).data", "translate(label).0.as_ptr()")
        layer += "impl Snapshot {" + definition(overlay, "unsafe fn send(") + "}"
    elif "fn draw_chapter_error(" in reader:
        start = white.index("pub(in crate::app) enum Notice")
        methods.append(white[start:white.index("#[inline(never)]", start)])
    (work / "layer.inc").write_text(layer)
    if "fn draw_chapter_error(" in reader:
        draw = definition(reader, "fn draw_chapter_error(").replace('target_os = "none", ', '')
    (work / "chapter.inc").write_text("impl Reader { fn error(&self, radio: bool, access: ()) {"
                                      + body + "} " + draw + "}")
    methods += [definition(white, sig) for sig in (
        "struct Recorded {", "struct Frame {", "unsafe fn record_notice(",
        "pub(in crate::app) unsafe fn notice", 'unsafe extern "C" fn feed(',
        "unsafe fn refresh(", "fn detach(")]
    methods.extend(["impl Frame {", *[definition(white, "unsafe fn " + name + "(")
                                      for name in ("target", "paint", "paint_over", "install")], "}"])
    constants = re.findall(r"^const (?:OVERHEAD|BUDGET|NOTICE_BYTES):.*", white, re.M)
    (work / "white_notice.inc").write_text("\n".join(constants + methods))
    binary = work / "notice"
    (work / "notice.rs").write_bytes((HERE / "white_notice.rs").read_bytes())
    subprocess.run(["rustc", "--edition=2021", "--cfg", 'feature="band-only"', work / "notice.rs",
                    "-L", target / "deps", "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", binary], check=True)
    # The X3 path must abandon the transfer without returning to refresh.
    assert subprocess.run([binary, "abort"], timeout=10).returncode == 42
    # First recording for each theme. Geometries use the same 528 x 792 view.
    rows = expected[0].decode().splitlines()[::112]
    facts = "".join(" ".join(row.split()[4:12]) + "\n" for row in rows)
    actual = subprocess.check_output([binary], input=facts, text=True, timeout=10)
    # Host allocation sizes differ from the C3 fixture. The X3 fatal abort X
    # belongs to the native test, the live differential uses the X4 refusal.
    reference = re.sub(r"O\d+|A7920|A\d+|P\d+|X", lambda m: (
        "S" if m[0].startswith("A") and m[0] != "A7920" else m[0][:1].replace("X", "")), expected[1].decode())
    for i, (live, frozen) in enumerate(zip(actual.splitlines(), reference.splitlines(), strict=True)):
        assert live == frozen, (i, live, frozen)
    print(f"{len(actual.splitlines())} white notice traces matched")


def main():
    target = Path(sys.argv[1])
    with TemporaryDirectory() as temp:
        work = Path(temp)
        generate(work)
        replay_methods(work)
        listing = (RECORDER / "ListBandPresentation.cpp").read_text()
        (work / "feed.inc").write_text(definition(listing, "uint32_t ListBandPresentation::feed("))

        # The native white notice and its entry are gone. Their last text drives the live recorder,
        # and is the reference of the Rust notice.
        (work / "entry.inc").write_text(definition(theme("BaseTheme.cpp"), 'extern "C" bool xp_native_popup_band('))
        white = definition(popup_parent(), "bool ListBandPresentation::showWhitePopup(")

        def run(source):
            signatures = ["bool ListBandPresentation::" + method + "(" for method in
                          ("prepareWhite", "submitPopup", "install")]
            signatures.append("ListBandPresentation::~ListBandPresentation(")
            (work / "white.inc").write_text("\n".join([white, *(definition(source, sig) for sig in signatures)]))
            native = work / "native"
            subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-I", work, "-I", REFERENCE.parent, "-I", ROOT / "src",
                            "-I", ROOT / "lib/GfxRenderer", "-DFREEINK_DEVICE_X3=1", "-DWHITE_FEED_TEST",
                            "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "PopupRecording.cpp",
                            "-o", native], check=True)
            result = subprocess.run([native], capture_output=True, timeout=10)
            if result.returncode:
                sys.stderr.buffer.write(result.stderr)
                result.check_returncode()
            return result.stdout, result.stderr

        expected = run(popup_parent())
        actual = run(listing)
        assert actual == expected, "popup recording or submission changed"
        check_notice(work, target, expected)
        check = work / "check"
        subprocess.run(["rustc", "--edition=2021", HERE / "popup_recording.rs", "-L", target / "deps",
                        "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", check], check=True)
        subprocess.run([check], input=actual[0], check=True, timeout=10)


if __name__ == "__main__":
    main()
