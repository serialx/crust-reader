"""Compare live C3 capture decisions and the host Rust implementation to the H10 parent."""
from difflib import unified_diff
from pathlib import Path
import re
from subprocess import DEVNULL, run
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
sys.path.insert(0, str(HERE.parent / "h3"))
sys.path.insert(0, str(HERE.parent))
import sdk_painter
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
                                   "struct Chrome {", "std::unique_ptr<Chrome> makeChrome(",
                                   "void setActionIcon(",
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


# HeaderProps fields that header_paint reads. Header.cpp varies each of them,
# except the touch, tap and constant fields that draw nothing.
HEADER_FIELDS = set("""title rightLabel titleText subtitleText styles titleOffsetY borderEdges leadingIcon leadingAction
    leadingStyles leadingSize trailingIcon trailingAction trailingStyles trailingSize sidePadding actionOffsetY status
    bleed""".split())
STATUS_FIELDS = set("showBattery battery batteryLeft stripHeight edgeInset clockText clockCentered".split())
BATTERY_FIELDS = set("percent charging label text glyphWidth glyphHeight gap".split())


def header_fields(theme, prepared):
    """Reject a header property that the firmware sets and header_paint does not know."""
    set_here = "\n".join([*(definition(theme, s) for s in (
        "void BaseTheme::applyHeaderStatus(", "freeink::ui::Rect BaseTheme::headerBand(",
        "static inline freeink::ui::Rect configureHeader(")),
        definition(prepared, "void setTrailingIcon(")])
    found = [set(re.findall(pattern, set_here)) for pattern in (
        r"\bprops\.(\w+)", r"\bstatus\.(\w+)", r"\bbattery\.(\w+)")]
    unknown = [names - known for names, known in zip(found, (HEADER_FIELDS, STATUS_FIELDS, BATTERY_FIELDS))]
    if any(unknown) or not all(found):
        raise SystemExit(f"Review header_paint for these header properties: {unknown}")
    for constant in ("status.batteryLeft = false;", "status.clockCentered = false;"):
        if set_here.count(constant.split(" =")[0]) != 1 or constant not in set_here:
            raise SystemExit(f"header_paint draws only the case: {constant}")


def headers(build):
    components = ROOT / "src/components"
    theme = (components / "themes/BaseTheme.cpp").read_text()
    prepared = (components / "PreparedHeader.h").read_text()
    header_fields(theme, prepared)
    for old, new in (("props.titleOffsetY = 0;", "props.subtitle = title;"),
                     ("status.batteryLeft = false;", "status.batteryLeft = true;")):
        assert old in theme
        try:
            header_fields(theme.replace(old, new), prepared)
        except SystemExit:
            continue
        raise SystemExit(f"Accepted a header with {new}")
    sdk_painter.check(build, HERE / "Header.cpp", components / "HeaderPaint.h", {
        "order": ("target.stroke(body, ink, 1);", ""), "bolt": ("0x18, 0x30", "0x18, 0x31"),
        "reserve": ("layout.batteryWidth - 8)", "layout.batteryWidth - 7)"),
        "label": ("size.width + 6)", "size.width + 5)"),
        "clock": ("rect.x + inset)", "rect.x + inset + 1)")})


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        build = Path(tmp)
        compare(capture(build))
        run(["rustc", "--edition=2021", "-Dwarnings", HERE / "probe.rs", "-o", build / "rust"], check=True)
        compare(trace(build / "rust"))
        headers(build)
