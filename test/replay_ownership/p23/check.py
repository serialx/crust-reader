"""Run the image viewer over a scripted world and compare each physical call with the native owner.

Exercise the shipping bands, rows and passes over the frozen native composition adapter.
native.golden is the trace of the native owner before Rust took over the rows and passes.
"""
from difflib import unified_diff
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE.parent), str(ROOT / "test/reader_lifecycle")]
from list_source import list_source
from test_popup_resource import definition, replace_once

APP = ROOT / "rust/crates/xp-ffi/src/app"
MODULES = ("bands", "rows", "passes", "composed")
UTIL = ROOT / "src/activities/util"
COMPONENTS = ROOT / "src/components"
# The C3 sizes do not hold with host pointers. The firmware build checks them.
SIZES = re.compile(r"^static_assert\(sizeof\((?:Loan|Compose)\).*?;\n", re.M | re.S)
BOARD = """#pragma once
namespace BoardConfig {
enum class DisplayController { UC8253, SSD1677, UC8179 };
struct Board { int displayWidth, displayHeight; DisplayController displayController; };
inline Board ACTIVE{792, 528, DisplayController::UC8253};
inline bool usesX4BandPath() { return ACTIVE.displayController != DisplayController::UC8253; }
inline bool usesUc8279dBandPath() { return false; }
}
"""
FLAGS = ["-std=c++20", "-O2", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DEVICE_X4=1", "-DFREEINK_DRIVER_UC8253_X3=1",
         "-DCONFIG_IDF_TARGET_ESP32C3=1"]


def extract(work, edits):
    def source(path):
        text = path.read_text()
        for name, before, after in edits:
            if name == path.name:
                text = replace_once(text, before, after)
        return text

    app, components = work / "app", work / "components"
    app.mkdir()
    components.mkdir()
    native, removed = SIZES.subn("", source(HERE / "frozen/ViewerBands.cpp"))
    if removed != 2:
        raise ValueError("The size checks of ViewerBands.cpp moved")
    (work / "ViewerBands.cpp").write_text(native)
    (work / "ViewerBands.h").write_text((HERE / "frozen/ViewerBands.h").read_text())
    # ViewerHints.cpp needs the fonts. The page double draws no hints.
    (work / "ViewerHints.h").write_text('#include "World.h"\n' + (HERE / "frozen/ViewerHints.h").read_text())
    for name in ("ResidentImageFrame.cpp", "ResidentImageFrame.h"):
        (components / name).write_text(source(COMPONENTS / name))
    for name in ("GfxRenderer.h", "components/ListBandPresentation.h"):
        (work / name).write_text('#pragma once\n#include "World.h"\n')
    (work / "BoardConfig.h").write_text(BOARD)
    (work / "PanelDrivers.h").write_text('#pragma once\n#include "BoardConfig.h"\n')
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])

    rust = ROOT / "rust/crates"
    glyph = (rust / "xp-core/src/glyph/mod.rs").read_text()
    (work / "glyph.inc").write_text("".join(
        "#[repr(C)]\n" + derive + definition(glyph, f"pub struct {name} {{") + "\n"
        for derive, name in (("#[derive(Clone, Copy)]\n", "Clip"), ("", "GlyphTarget"))))
    listing = list_source()
    (work / "list.inc").write_text("use core::ffi::c_void;\n" +
                                   listing[listing.index("type Raw"):listing.index("    fn freeink_x3")] + "}\n")
    boot = (rust / "xp-ui/src/boot/mod.rs").read_text()
    (app / "boot.inc").write_text("".join(["#[derive(Clone, Copy, Default)]\n" + definition(boot, f"pub struct {name} {{") + "\n"
                                           for name in ("ImageState", "ImageRetry")] +
                                          [definition(boot, "pub fn image_hints(") + "\n"]))
    visit = source(APP / "viewer/mod.rs")
    methods = "\n".join(definition(visit, f"    fn {name}(") for name in ("commit_image", "sibling"))
    (app / "visit.inc").write_text(f"impl Visit {{\n{methods}\n}}\n#[derive(Default)]\n" +
                                   definition(visit, "struct Progress {") + "\n" + definition(visit, "impl Progress {"))
    popup = source(APP / "popup.rs")
    (work / "over_bands.inc").write_text("\n".join(definition(popup, signature) for signature in (
        "pub(super) enum Place {", "unsafe fn place_label(", "pub(super) unsafe fn over_bands(")).replace("pub(super)", "pub"))
    device = APP / "viewer/device"
    (app / "viewer.rs").write_text((HERE / "device.rs").read_text() +
                                   "use crate::{app::scene::list, panel, physical};\n" +
                                   "".join(f"mod {name};\n" for name in MODULES))
    for name in MODULES:
        (app / f"{name}.rs").write_text(source(HERE / "frozen/composed.rs.inc" if name == "composed" else device / f"{name}.rs"))
    with (app / "bands.rs").open("a") as out:
        out.write((HERE / "frozen/prepare.inc").read_text())
    # Here xp_ui is a module, not a crate.
    with (app / "composed.rs").open("a") as out:
        out.write("use super::xp_ui;\n")
    adapter = app / "composed.rs"
    adapter.write_text(replace_once(adapter.read_text(), "pub(super) unsafe fn over(image: Raw)", "unsafe fn native(image: Raw)") + """
impl Composed {
    pub(super) fn over(image: Option<pages::Owned>) -> Option<Self> {
        let ptr = image.map_or(ptr::null_mut(), |page| mem::ManuallyDrop::new(page).0);
        unsafe { Self::native(ptr) }
    }
}
""")
    display = rust / "xp-ffi/src/display/source.rs"
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text().replace("SOURCE", str(display)))


def rustc(*args):
    subprocess.run(["rustc", "--edition=2021", *args], check=True, cwd=ROOT / "rust")


def run(work, edits=()):
    extract(work, edits)
    library = work / "libprobe.a"
    rustc("--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "viewer"
    subprocess.run([os.environ.get("CXX", "c++"), *FLAGS, "-I", work, "-I", HERE, "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "Native.cpp",
                    library, "-ldl", "-pthread", "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=120)
    if result.returncode:
        raise SystemExit(result.stderr or f"exit {result.returncode}")
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        output = run(Path(directory).resolve())
    expected = (HERE / "native.golden").read_text()
    if output != expected:
        raise SystemExit("".join(unified_diff(expected.splitlines(True), output.splitlines(True), "native.golden", "Rust")))
    print(output.splitlines()[-1])
