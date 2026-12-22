"""Run the native publication and recovery code with both splash owners."""
import os
from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once


def extract(work, root=ROOT):
    components = root / "src/components"
    gfx = (root / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = gfx.index("const PresentationSource* presentationSource() const")
    (work / "renderer.inc").write_text(gfx[start:gfx.index("#endif", start)])
    simple = (components / "SimpleScreenPresentation.cpp").read_text()
    popup = (components / "PopupPresentation.cpp").read_text()
    restore = definition(popup, 'extern "C" bool xp_native_restore_navigation(')
    startup = (root / "src/activities/boot_sleep/StartupResources.cpp").read_text()
    reader = root / "src/activities/reader"
    home = definition((components / "ListBandChrome.cpp").read_text(), "bool replayHome(void* owner,")
    end = (reader / "EndOfBookOptions.cpp").read_text()
    # Stop at the first typed read. This fixture only supplies a source prefix.
    home = home[:home.index("  const auto& home =")] + "  return true;\n}"
    destructor = definition(end, "EndOfBookOptions::~EndOfBookOptions()")
    destructor = replace_once(destructor, "new (std::nothrow) Navigation(*this, *receipt)", "next()")
    (work / "native.inc").write_text("\n".join([
        definition(startup, 'extern "C" void xp_native_splash_publish('),
        definition(popup, "bool restorePopupUnderlay("), restore,
        definition((components / "MenuPresentation.cpp").read_text(), 'extern "C" void xp_native_menu_forget('),
        definition((reader / "RustEpubResources.cpp").read_text(),
                   "bool borrowPendingToolbar(const PresentationSource& source,"),
        home, destructor,
        definition(simple, 'extern "C" void* xp_native_wifi_commit('),
        definition(simple, 'extern "C" void xp_native_wifi_relocate('),
        definition(simple, 'extern "C" bool xp_native_simple_current('),
        definition((components / "WifiPresentation.cpp").read_text(), 'extern "C" uint16_t xp_native_wifi_loan('),
        'extern "C" void xp_native_simple_band_release(SimpleBands* owner) {',
        definition(simple, "if (owner->headerId == XP_UI_WIFI_HEADER)"), "}"]))


def build(work, harness=HERE, root=ROOT):
    extract(work, root)
    app = root / "rust/crates/xp-ffi/src/app"
    binding = (app / "startup/replay.rs").read_text()
    (work / "binding.rs").write_text(binding[binding.index("#[repr(C)]\npub(in crate::app) struct Binding"):
                                             binding.index("const _: ()")])
    (work / "app.rs").write_text((harness / "wifi.rs").read_text())
    (work / "app").mkdir()
    (work / "app/replay.rs").write_text((app / "wifi/replay.rs").read_text())
    # As in H6, add a child module to access the original private wire fields.
    (work / "loans.rs").write_text((harness.parent / "h4/loans.rs").read_text() +
                                  f'\n#[path = "{harness / "pilot.rs"}"] mod pilot;\n')
    (work / "probe.rs").write_text('#![allow(dead_code)]\nmod loans; mod app;\n'
                                  f'#[path = "{harness.parent / "h6/bands.rs"}"] mod bands;\n')
    features = runpy.run_path(str(harness.parent / "h3/check.py"))["FEATURES"]
    flags = [arg for f in features for arg in ("--cfg", f'feature="{f}"')]
    rustc = ["rustc", "--edition=2021"]
    lib = work / "libxp_display.rlib"
    subprocess.run([*rustc, "--crate-name=xp_display", "--crate-type=rlib", *flags,
                    "crates/xp-display/src/lib.rs", "-o", lib], cwd=ROOT / "rust", check=True)
    archive = work / "pilot.a"
    subprocess.run([*rustc, "--cfg", "x3", "--crate-type=staticlib", "-C", "panic=abort", "-Dwarnings",
                    work / "probe.rs", "--extern", f"xp_display={lib}", "-o", archive], cwd=ROOT / "rust", check=True)
    exe = work / "publish"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", work, "-I", root / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", harness / "Publish.cpp",
                    archive, "-ldl", "-pthread", "-o", exe], check=True)
    return exe


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        subprocess.run([build(Path(tmp))], check=True, timeout=30)
