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
    restore = definition(popup, 'extern "C" bool xp_native_restore_navigation()')
    # Keep the legacy guard as a control. The coexistence version also accepts
    # the Rust pair supplied by its caller, only in the renderer's direct slot.
    mixed = replace_once(restore, "xp_native_restore_navigation()", "restoreRoot(PresentationSource::Replay splash)")
    # Q3 moved the render guard to Rust. Its device branch is exercised by viewer_popup.py.
    mixed += """
extern "C" bool restoreMixed(PresentationSource::Replay splash) {
  if (!display.usesBandPath()) return false;
  if (RenderLock::heldByCaller()) return restoreRoot(splash);
  RenderLock lock;
  return restoreRoot(splash);
}
"""
    mixed = replace_once(mixed, "!origin || origin->replay != BootSplashPresentation::replay",
                         "!matchesSplash(origin, splash)")
    reader = root / "src/activities/reader"
    home = definition((components / "ListBandChrome.cpp").read_text(), "bool replayHome(void* owner,")
    end = (reader / "EndOfBookOptions.cpp").read_text()
    # Stop at the first typed read. This fixture only supplies a source prefix.
    home = home[:home.index("  const auto& home =")] + "  return true;\n}"
    destructor = definition(end, "EndOfBookOptions::~EndOfBookOptions()")
    destructor = replace_once(destructor, "new (std::nothrow) Navigation(*this, *receipt)", "next()")
    (work / "native.inc").write_text("\n".join([
        definition((components / "BootSplashPresentation.cpp").read_text(), "bool BootSplashPresentation::replay("),
        definition(popup, "bool restorePopupUnderlay("), restore, mixed,
        definition((components / "MenuPresentation.cpp").read_text(), 'extern "C" void xp_native_menu_forget('),
        definition((reader / "RustEpubResources.cpp").read_text(),
                   "bool borrowPendingToolbar(const PresentationSource& source,"),
        home, destructor,
        "void finish(SimpleBands* owner) {",
        definition(simple, "if (owner->headerId == XP_UI_BOOT_HEADER)"),
        definition(simple, "if (owner->headerId == XP_UI_WIFI_HEADER)"), "}"]))


def build(work, harness=HERE, root=ROOT):
    extract(work, root)
    # As in H6, add a child module to access the original private wire fields.
    (work / "loans.rs").write_text((harness.parent / "h4/loans.rs").read_text() +
                                  f'\n#[path = "{harness / "pilot.rs"}"] mod pilot;\n')
    (work / "probe.rs").write_text('#![allow(dead_code)]\nmod loans;\n'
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
