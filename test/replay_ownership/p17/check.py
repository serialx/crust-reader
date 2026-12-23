"""Exercise the stored XTC chapter callback, its cuts and both hit banks."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p03.check import H9, definition, fixture, replace_once


def cpp(work):
    fake = replace_once(fixture(work), "bool install() { return true; }", """
        bool install() {
          if (scenario == "install") return false;
          if (chapterCuts) measure(*chapterCuts, scene);
          return true;
        }
        static void measure(XpChapterCuts&, const XpUiScene&);
        XpChapterCuts* chapterCuts = nullptr;
        unsigned bands() { return 2; }
        """)
    fake = replace_once(fake, "(scene.command_count == 2 || scene.command_count == 4)", "scene.command_count >= 2")
    fake = replace_once(fake, "void measureSpace(int) {}", 'void measureSpace(int) {} bool active() { return scenario != "metrics"; }')
    fake = replace_once(fake, "int angle = 1;", """
        int angle = 1;
        void drawUiText(const XpUiCommand&, XpUiRect, const char* s) { note(s); note("stamp"); }
        """)
    (work / "fixture.inc").write_text(fake)
    source = ROOT / "src"
    xtc = (source / "activities/reader/XtcPhysical.cpp").read_text()
    start = xtc.index("struct ChapterLabels {")
    labels = xtc[start:xtc.index("#if !FREEINK_BAND_ONLY\nbool list(")]
    (work / "labels.inc").write_text("\n".join([
        labels.replace("#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3", "#if 1"),
        definition(xtc, "bool installXtcChapters("), definition(xtc, "void* deliverXtcChapters(")]))
    simple = (source / "components/SimpleScreenPresentation.cpp").read_text()
    menu = (source / "components/MenuPresentation.cpp").read_text()
    (work / "simple.inc").write_text("\n".join([
        definition(simple, "struct SimpleDelivery ") + ";", definition(simple, "struct SimpleBinding ") + ";",
        definition(simple, "struct XtcChapterBands ") + ";", "constexpr uint32_t xtcChapterLoan = UINT32_MAX - 1;",
        definition(simple, "[[gnu::noinline]] static void* prepareXtcChapters("),
        definition(simple, 'extern "C" bool xp_native_simple_current('),
        definition(menu, 'extern "C" void xp_native_menu_forget('),
        'extern "C" void xp_native_simple_band_release(void* raw) { auto* owner = static_cast<SimpleBands*>(raw);',
        definition(simple, "if (owner->headerId == xtcChapterLoan)"), "abort(); }"]))


def rust(work):
    crates = ROOT / "rust/crates"
    chapters = crates / "xp-ffi/src/app/epub/xtc/chapters"
    tree = work / "app/chapters"
    tree.mkdir(parents=True)
    (work / "xp_ui").mkdir()
    replay = (chapters / "replay.rs").read_text()
    # The host receipt and frame pointer need eight-byte alignment. Firmware checks the RV32 bank.
    layout = definition(replay, "const _: () =") + ";"
    replay = replace_once(replay, layout, "").replace("xp_ui::", "crate::xp_ui::").replace("core::{mem::align_of, slice}", "core::slice")
    (tree / "replay.rs").write_text(replay)
    (tree / "cuts.rs").write_text((chapters / "cuts.rs").read_text().replace("use xp_ui::", "use crate::xp_ui::"))
    binding = (crates / "xp-ffi/src/app/startup/replay.rs").read_text()
    shared = "\n".join(definition(binding, "pub(in crate::app) struct " + name + " ").join(("#[repr(C)]\n", ""))
                       for name in ("Binding", "Delivery"))
    deliver = definition(binding, "pub(in crate::app) unsafe fn deliver(")
    (work / "binding.rs").write_text(shared + "\nimpl Binding {\n" + deliver + "\n}\n")
    (work / "xp_ui/scene.rs").write_text((crates / "xp-ui/src/scene.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())
    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort",
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    return lib


def build(work):
    cpp(work)
    lib = rust(work)
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", work, "-I", H9,
                    HERE / "Chapters.cpp", lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
