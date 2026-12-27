"""Compare the Rust owner of the reader action labels with the last native one, kept in ../reference.

With --faults, also check that seeded defects in the Rust adapter fail the comparison.
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
REFERENCE = HERE.parent / "reference"
sys.path[:0] = [str(HERE.parent), str(ROOT / "test/reader_lifecycle")]
from list_source import list_source
from test_popup_resource import definition, replace_once

FAULTS = (
    ("a refused label keeps its plan", "self.plans.slots_mut()[index] = None;", ""),
    ("the page budget is ignored", "self.underlay + self.plans.bytes()", "self.plans.bytes()"),
    ("a lower value is accepted", "progress < old", "progress > 100 && progress < old"),
    ("a third label replaces the second", "*next.messages.get_mut(count)? =", "*next.messages.get_mut(count.min(1))? ="),
    ("a moved box is accepted", "|| !same_box(next.text(index), &*request.bounds)", ""),
    ("an interrupted transfer is remembered", "frame.completed == BandGeometry::current().height", "true"),
    ("a label in RAM is remembered", "&& (XP_APP_TEXT_FACTS.flash)(next.messages[index])", ""),
    ("a refused receipt is published", "(self.source.remember)(self.source.owner, &next)",
     "((self.source.remember)(self.source.owner, &next) || true)"),
    ("the first band is not checked", "!frame.first_band() || ", ""),
    ("the first band is painted twice", "if frame.calls == 0 {", "if frame.calls == u32::MAX {"),
    ("a font scan is ignored", "            || t.scanning != 0\n", ""),
    ("the wrong orientation is recorded", "turn(self.orientation as u8);", ""),
    ("the current orientation is lost", "turn(previous);", ""),
    ("a single read becomes repeatable", "if repeated { &REPEATED } else { &ONCE }", "{ let _ = repeated; &REPEATED }"),
    ("Quick Resume input is dropped",
     "item.page.allow_changed_source = allows_changed_source(out);", ""),
    ("the page pixels stay allocated", "item.page.release_pixels();", ""),
    ("the panel polarity is ignored", "if frame.inverted {", "if frame.inverted && first > 9999 {"),
    ("a lost source is not abandoned", "freeink_x3_abandon_band();\n        }", "}"),
)


def between(text, start, end):
    assert text.count(start) == 1, start
    first = text.index(start)
    return text[first:text.index(end, first)]


def native(work):
    components = ROOT / "src/components"
    recorder = REFERENCE / "recorder/components"
    header = (recorder / "ListBandPresentation.h").read_text()
    source = (recorder / "ListBandPresentation.cpp").read_text()
    theme = (components / "themes/BaseTheme.cpp").read_text()
    labels = (REFERENCE / "ReaderActionPresentation.h").read_text()
    action = (REFERENCE / "ReaderActionPresentation.cpp").read_text()
    adopt = (ROOT / "src/activities/boot_sleep/StartupResources.cpp").read_text()
    methods = ("size_t ListBandPresentation::planBytes(", "bool ListBandPresentation::reservePopupPlans(",
               "bool ListBandPresentation::capturePopup(", "bool ListBandPresentation::paintRows(",
               "bool ListBandPresentation::prepareRaster(", "bool ListBandPresentation::install(",
               "uint32_t ListBandPresentation::feed(", "ListBandPresentation::~ListBandPresentation(")
    overhead = source[source.index("constexpr size_t planArrayOverhead"):]
    (work / "native.inc").write_text("\n".join([
        "#define FREEINK_BAND_ONLY 1",
        definition((components / "UiPlanMetrics.h").read_text(), "class UiPlanMetrics {") + ";",
        """struct ListBandPresentation {
  using Release = void (*)(void*);
  using Raster = bool (*)(void*, const XpGlyphTarget&);
  enum class PopupUnderlay { Standard, Bookmarks, Settings };
  struct Receipt { uint32_t pixelDigest; bool operationDigest; int status; };
""",
        definition(header, "struct Popup {") + ";",
        """  ListBandPresentation(GfxRenderer& r, const XpUiScene&) : renderer(r) {}
  ~ListBandPresentation();
  GfxRenderer& renderer;
  XpGlyphTarget target{};
  struct { XpDisplaySource source; } homeSource{};
  struct { bool capture; } preview{};
  std::unique_ptr<uint8_t[]> scratch;
  uint8_t* borrowedStrip = nullptr;
  uint16_t completedRows = 0;
  unsigned calls = 0;
  uint32_t fontGeneration = 0;
  bool complete = false, installed = false, wireInverted = false;
  static constexpr bool invert = false;
  Raster raster = nullptr;
  void* rasterOwner = nullptr;
  Release releaseRaster = nullptr;
  Receipt* recording = nullptr;
  std::unique_ptr<int> sampledHeader;
  PopupUnderlay popupUnderlay = PopupUnderlay::Standard;
  uint16_t underlayPlanBytes = 0;
  uint8_t planCapacity = 0;
  unsigned popupCount = 0, checkedPopups = UINT_MAX;
""",
        definition(header, "struct DropPlan {") + ";",
        "  using OwnedPlan = std::unique_ptr<XpUiPlan, DropPlan>;",
        "  OwnedPlan listPlan;\n  std::unique_ptr<OwnedPlan[]> popupPlans;",
        "  " + re.search(r"uint8_t\* strip\(\) const .*", header)[0],
        "  " + re.search(r"void accountUnderlay\(.*", header)[0],
        """  unsigned bands() const { return calls; }
  bool operationSignature(uint32_t&) const { assert(false); }
  void includeHeaderMetrics() { assert(false); }
  bool prepareRaster(Raster, void*, Release, uint8_t* = nullptr);
  bool install(bool = false);
  bool paintRows(uint8_t*, int, int);
  size_t planBytes() const;
  bool reservePopupPlans(unsigned);
  bool capturePopup(const Popup&, unsigned);
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t);
  static constexpr int bandRows = residentpanel::bandRows;
};""",
        overhead[:overhead.index(";") + 1],
        definition(source, "struct RustRecording {") + ";\nextern \"C\" XpUiPlan* xp_popup_record(const RustRecording* request);",
        *(definition(source, name) for name in methods),
        *(definition(theme, name) for name in ("Rect BaseTheme::popupBounds(", "void BaseTheme::paintPopup(",
                                               "Rect BaseTheme::paintPopupProgress(")),
        (REFERENCE / "PopupRecord.inc").read_text(),
        "static GfxRenderer& popupRenderer(const RustRecording&) { return renderer; }",
        "static void popupHeaderMetrics() { assert(false); }",
        definition(labels, "struct ReaderActionLabels {") + ";",
        definition(labels, "struct ReaderActionPresentation {") + ";",
        between(action, "namespace {\nusing Frame", "#endif"),
        definition(adopt, 'extern "C" void xp_native_splash_adopt('),
    ]))


def rust(work, change=None):
    src = ROOT / "rust/crates/xp-ffi/src"
    app = src / "app"
    (work / "app/epub/render").mkdir(parents=True, exist_ok=True)
    actions = (app / "epub/render/actions.rs").read_text().replace("use xp_core::", "use crate::xp_core::")
    # A host frame has wider pointers. The shipping text asserts the kept C3 sizes.
    actions = replace_once(actions, "const FRAME_BYTES: usize = 248;", "const FRAME_BYTES: usize = 512;")
    if change:
        actions = replace_once(actions, *change)
    (work / "app/epub/render/actions.rs").write_text(actions + """
#[no_mangle]
extern "C" fn test_owner_bytes(frame: bool) -> usize {
    if frame { size_of::<Storage>() } else { size_of::<Detached>() }
}
""")
    shown = (app / "scene/shown_list.rs").read_text()
    (work / "sleep_flag.rs").write_text(definition(shown, "pub(in crate::app) unsafe fn for_sleep("))
    listing = list_source()
    (work / "list.rs").write_text(
        between(listing, "pub(in crate::app) type Use", "    fn freeink_x3_abandon_band") + "}\n")
    popup = (app / "popup.rs").read_text()
    (work / "popup.rs").write_text("\n".join([
        "#[repr(C)]\n#[derive(Default)]", definition(popup, "pub struct Facts {"),
        *(definition(popup, "pub(super) unsafe fn " + name + "(") for name in ("label_bounds", "record_label"))]))
    pages = (app / "epub/render/pages.rs").read_text()
    (work / "strip.rs").write_text("\n".join([
        "pub(super) const ROWS: usize = 80;", between(pages, "pub(in crate::app::epub) struct Strip(", "impl Strip {"),
        definition(pages, "impl Strip {"), definition(pages, "impl Drop for Strip {")]))
    assert "pub(in crate::app::epub) const ROWS: usize = 80;" in pages
    resources = (app / "epub/render_resources.rs").read_text()
    (work / "labels.rs").write_text("#[derive(Clone, Copy, Default)]\n#[repr(C)]\n" +
                                    definition(resources, "pub(in crate::app) struct ActionLabels {"))
    (work / "band_geometry.rs").write_text(re.sub(
        r"^//!.*\n", "", (app / "epub/band_geometry.rs").read_text(), flags=re.M))
    glyph = (ROOT / "rust/crates/xp-core/src/glyph/mod.rs").read_text()
    (work / "glyph.rs").write_text("\n".join(["#[repr(C)]\n#[derive(Clone, Copy)]", definition(glyph, "pub struct Clip {"),
                                              "#[repr(C)]", definition(glyph, "pub struct GlyphTarget {")]))
    source = (src / "display/source.rs").read_text()
    (work / "display_source.rs").write_text("use core::ffi::c_void;\n#[repr(C)]\n" +
                                            definition(source, "pub struct DisplaySource {"))
    screens = [f for f in src.rglob("*.rs") if "struct PixelCheck(" in f.read_text()]
    assert len(screens) == 1, screens
    screen = screens[0].read_text()
    (work / "pixel_check.rs").write_text("\n".join([
        "pub(crate) struct PixelCheck(*const Owner);", definition(screen, "impl PixelCheck {"),
        definition(screen, "impl Drop for PixelCheck {")]))
    (work / "app/stable_owner.rs").write_text((app / "stable_owner.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())


def link(work, target, obj):
    lib = work / "probe.a"
    # No cwd: xp_ui comes from a cargo run outside rust/, so both use the default toolchain.
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on",
                    "-Copt-level=1", "--cfg", 'feature="ssd1677-resident"', work / "probe.rs", "-L", target / "deps",
                    "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", lib], check=True)
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), obj, lib, "-o", exe], check=True)
    return exe


def main():
    target = Path(sys.argv[1]).resolve()
    with TemporaryDirectory() as directory:
        work = Path(directory)
        native(work)
        rust(work)
        obj = work / "Actions.o"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-DFREEINK_DEVICE_X3=1",
                        "-DFREEINK_DEVICE_X4=1", "-DCONFIG_IDF_TARGET_ESP32C3=1", "-I", work, "-I", HERE.parent / "h8",
                        "-I", ROOT / "src", "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                        "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-c", HERE / "Actions.cpp", "-o", obj],
                       check=True)
        subprocess.run([link(work, target, obj)], check=True, timeout=60)
        if "--faults" in sys.argv[2:]:
            def reject(index):
                copy = work / str(index)
                copy.mkdir()
                rust(copy, FAULTS[index][1:])
                return subprocess.run([link(copy, target, obj)], capture_output=True, timeout=60).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")


if __name__ == "__main__":
    main()
