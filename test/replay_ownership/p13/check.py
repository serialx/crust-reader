"""Run the stored Details callback with the real list copier and a public test surface."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from list_source import list_source
from p03.check import H9, definition, fixture, replace_once


def build(work):
    app = ROOT / "rust/crates/xp-ffi/src/app"
    simple = (ROOT / "src/components/SimpleScreenPresentation.cpp").read_text()
    native = (ROOT / "src/activities/util/DetailsSurface.cpp").read_text()
    adapter = (ROOT / "src/activities/RustActivityAdapter.cpp").read_text()
    fake = replace_once(fixture(work), "bool install() { return true; }", """
      bool collect(XpUiPaint, bool) { return scenario != "collect"; }
      const XpUiCommand* collectedResource(unsigned) { return nullptr; }
      bool install() { return scenario != "install"; }
      template <class F> bool freezeResources(F, void*) { return true; }
      void* recordingList() { return nullptr; }
      bool nativePage(std::span<const uint8_t>, int, int, int, XpUiRect) { return true; }
    """)
    fake = replace_once(fake, "using Orientation = int;", """
      using Orientation = int;
      void* getFontCacheManager() { return this; }
    """)
    fake = replace_once(fake, "assert(p == current); current = nullptr;", "if (p == current) current = nullptr;")
    (work / "fixture.inc").write_text(fake)
    (work / "details.inc").write_text("\n".join([
        definition(simple, "struct SimpleDelivery {") + ";",
        definition(simple, "struct SimpleBinding {") + ";",
        definition(adapter, "bool RustActivityAdapter::replayFrame("),
        "namespace {", native[native.index("enum Resource"):native.index("void Surface::draw")],
        definition(native, "XpUiPaint Surface::resources()").split("[](void* p, const XpGlyphTarget*")[0]
        + "nullptr}; }", "}",
        definition(native, "bool takeDetailsCover()"),
        definition(native, 'extern "C" void xp_native_details_forget(void* raw)'),
        "#if FREEINK_DRIVER_UC8253_X3", "namespace {", native[native.index("struct Surface::CoverLoan"):]]))
    (work / "prepare.inc").write_text(definition(simple, "if (screen == XP_SIMPLE_DETAILS)"))
    binding = (app / "startup/replay.rs").read_text()
    (work / "binding.rs").write_text(binding[binding.index("#[repr(C)]\npub(in crate::app) struct Binding"):
                                             binding.index("const _: ()")])
    listing = list_source()
    (work / "list.rs").write_text(listing[listing.index("pub(in crate::app) type Use"):
                                          listing.index("    fn freeink_x3_abandon_band")] + "}\n")
    (work / "app").mkdir()
    (work / "app/replay.rs").write_text((app / "catalog/details/page/replay.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())
    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort",
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", ROOT / "src/activities/util",
                    "-I", work, "-I", H9, HERE / "Details.cpp", lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
