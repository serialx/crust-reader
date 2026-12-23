"""Compare the native rows of the image viewer with their Rust owner.

Both sides run the shipping app/viewer/device/bands.rs. One calls the shipping
ViewerBands.cpp and ResidentImageFrame.cpp. The other gets the edits of SWITCH, which
row 23 makes at its activation, and calls rows.rs. native.golden keeps the native trace for
the time after that.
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
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once

APP = ROOT / "rust/crates/xp-ffi/src/app"
UTIL = ROOT / "src/activities/util"
COMPONENTS = ROOT / "src/components"
SWITCH = (
    ('type Use = Option<unsafe extern "C" fn(Raw, Raw)>;', "type Use = list::Use;"),
    ("""        prepare(
            Prepare::Bare,
            raw(&mut Replay {
                loan,
                page: page.take(),
                confirmation: ptr::null_mut(),
                popups: ptr::null_mut(),
            }),
        )
""", "        rows::image(page.take(), loan.use_rows, loan.context, loan.detached)\n"),
    ("xp_native_reader_source(ptr::null_mut(), 9);",
     "xp_native_reader_source(ptr::from_ref(&WHITE).cast_mut().cast(), 9);"),
    ("#[derive(Clone, Copy, PartialEq, Eq)]\nenum Base {", """// The renderer keeps this address until the next screen, also after the viewer is gone.
struct Blank(#[allow(dead_code)] Source);
unsafe impl Sync for Blank {}
static WHITE: Blank = Blank(Source {
    owner: ptr::null_mut(),
    replay: rows::white,
});
#[derive(Clone, Copy, PartialEq, Eq)]
enum Base {"""),
    ("type ReplayFn = unsafe extern \"C\" fn(Raw, Use, Raw, Raw, bool) -> bool;", "type ReplayFn = list::Replay;"),
)
# The C3 sizes do not hold with host pointers. The firmware build checks them, and c3.rs checks rows.rs.
SIZES = re.compile(r"^static_assert\(sizeof\((?:Source|Image|Frame::Popup|ResidentImageFrame)\).*?;\n", re.M | re.S)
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
    native, removed = SIZES.subn("", source(UTIL / "ViewerBands.cpp"))
    if removed != 4:
        raise ValueError("The size checks of ViewerBands.cpp moved")
    (work / "ViewerBands.cpp").write_text(native)
    (work / "ViewerBands.h").write_text((UTIL / "ViewerBands.h").read_text())
    for name in ("ResidentImageFrame.cpp", "ResidentImageFrame.h"):
        (components / name).write_text(source(COMPONENTS / name))
    for name in ("GfxRenderer.h", "ViewerImagePresentation.h", "components/ReaderActionPresentation.h"):
        (work / name).write_text('#pragma once\n#include "World.h"\n')
    (work / "BoardConfig.h").write_text(BOARD)
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])

    rust = ROOT / "rust/crates"
    glyph = (rust / "xp-core/src/glyph/mod.rs").read_text()
    (work / "glyph.inc").write_text("".join(
        "#[repr(C)]\n" + derive + definition(glyph, f"pub struct {name} {{") + "\n"
        for derive, name in (("#[derive(Clone, Copy)]\n", "Clip"), ("", "GlyphTarget"))))
    listing = (APP / "scene/list.rs").read_text()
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
    bands = source(APP / "viewer/device/bands.rs")
    (app / "bands.rs").write_text(bands)
    for before, after in SWITCH:
        bands = replace_once(bands, before, after)
    (app / "bands_switched.rs").write_text(bands)
    device = (HERE / "device.rs").read_text()
    (app / "shipping.rs").write_text(device + '#[path = "bands.rs"]\nmod bands;\n')
    (app / "switched.rs").write_text(device + 'use crate::{app::scene::list, physical};\nmod rows;\n'
                                     '#[path = "bands_switched.rs"]\nmod bands;\n')
    (app / "rows.rs").write_text(source(HERE / "rows.rs"))
    for name in ("probe.rs", "c3.rs"):
        (work / name).write_text((HERE / name).read_text())


def rustc(*args):
    subprocess.run(["rustc", "--edition=2021", *args], check=True, cwd=ROOT / "rust")


def run(work, edits=()):
    extract(work, edits)
    rustc("-Dwarnings", "--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
          work / "c3.rs", "-o", work / "libc3.rmeta")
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
        raise SystemExit("".join(unified_diff(expected.splitlines(True), output.splitlines(True), "native.golden",
                                              "native and Rust")))
    print(output.splitlines()[-1])
