"""Run the stored reader list callback with the production delivery and sleep copier."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p03.check import H9, definition, fixture, replace_once


def between(text, start, end):
    start = text.index(start)
    return text[start:text.index(end, start)]


def slice_record(children, app):
    """The displayed record without its RV32 layout checks, and the reader labels."""
    record = (children / "displayed.rs").read_text()
    record = record[record.index("type Raw = "):]
    (app / "record.rs").write_text(record[:record.index("const _: ()")] + record[record.index("pub(in crate::app) const REPLAY"):])
    labels = (children / "menu_underlay.rs").read_text()
    (app / "labels.rs").write_text(labels[labels.index("/// The labels of a displayed list."):])


def build(work, main=HERE / "Lists.cpp", extra=None, compare=False):
    children = ROOT / "rust/crates/xp-ffi/src/app/epub/children"
    source = ROOT / "src/components"
    fake = replace_once(fixture(work), "(scene.command_count == 2 || scene.command_count == 4)", "scene.command_count")
    fake = replace_once(fake, "bool install() { return true; }", """
      enum class PopupUnderlay { None, Bookmarks } popupUnderlay{};
      enum class WindowScreen { ReaderMenu, List };
      XpChapterCuts* chapterCuts = nullptr;
      void record(Receipt& r, void*) { history = &r; }
      bool collect(XpUiPaint, bool) { return scenario != "collect"; }
      template <class F> bool freezeResources(F freeze, void* context) {
        for (unsigned i = 0; i < scene.command_count; ++i)
          if (scene.commands[i].kind != XP_UI_CLEAR && !freeze(context, *this, scene.commands[i], {2, 0, 20, 20})) return false;
        return true;
      }
      bool install() { return permit(); }
      bool listWindow(WindowScreen) { return true; }
    """)
    fake = replace_once(fake, "void measureSpace(int) {}",
                        "void measureSpace(int, int n) { note(\"space\", n); } bool active() { return false; }")
    fake = replace_once(fake, "const char* a, const char* b, bool back)",
                        "const char* a, const char* b, bool back, void* = nullptr, const HeaderSample* = nullptr, "
                        "bool themeRect = false)")
    fake = replace_once(fake, "note(a, back);", "note(a, back);\n    if (themeRect) note(\"theme rect\");")
    # A live list accepts every handle of the current generation.
    fake = replace_once(fake, "!p.resource_valid(p.context, 0, 1) && (history->source.owner || "
                        "!p.resource_valid(p.context, 11, 1)) &&", "")
    fake = replace_once(fake, "bool reproducesOriginal() {",
                        "bool reproducesOriginal() {\n    if (popupUnderlay == PopupUnderlay::Bookmarks) note(\"bookmarks\");")
    # Row 16 also refuses the allocation after a refused one.
    fake = replace_once(fake, "return attempts != deny;", "return attempts != deny && !(denyNext && attempts == deny + 1);")
    fake = replace_once(fake, "static bool permit() {", "static bool denyNext;\nstatic bool permit() {")
    if extra:
        fake = extra(work, fake)
    (work / "fixture.inc").write_text(fake)
    native = (source / "ReaderListPresentation.cpp").read_text()
    native = native[native.index("namespace {"):native.rindex("#endif")]
    # The build checks these RV32 layouts. Host pointers are wider.
    native = "\n".join(line for line in native.splitlines() if not line.startswith("static_assert("))
    (work / "native.inc").write_text(native)
    simple = (source / "SimpleScreenPresentation.cpp").read_text()
    (work / "loan.inc").write_text(between(
        simple, "if (screen == XP_SIMPLE_READER_LIST && length == sizeof(XpReaderListDelivery))",
        "  // The frame of this function is gone before a dialog"))

    (work / "app").mkdir()
    slice_record(children, work / "app")
    screens = (ROOT / "rust/crates/xp-ui/src/reader_chrome/list.rs").read_text()
    (work / "screen.rs").write_text(definition(screens, "#[repr(u8)]\n#[derive(Clone, Copy, PartialEq, Eq)]\npub enum Screen"))
    screens = (ROOT / "rust/crates/xp-ffi/include/xp_simple_screen.h").read_text()
    names = [line.strip(" ,") for line in between(screens, "  XP_SIMPLE_KEYBOARD", "}").splitlines()]
    (work / "ids.rs").write_text(f"pub const READER_LIST: u8 = {names.index('XP_SIMPLE_READER_LIST')};\n")
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())
    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort",
                    *(["--cfg", 'feature="simple-band-compare"'] if compare else []),
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include",
                    "-I", work, "-I", H9, "-I", HERE, main, lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
