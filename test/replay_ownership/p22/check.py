"""Compare the shipping owners of a dictionary page with the native owners that they replaced.

native.golden is the trace of DictionaryPresentation.cpp, ResidentImageFrame.cpp and
OptionPopup::wrapRows from the parent of row 22. The scripts, the scripted world and the
random walks are the same, so equal traces mean the same steps, bands and records.
publication.rs and option_popup/page.rs are the firmware files. owners.rs builds the modules
around them, and white.rs and physical.rs supply the services below them.
"""
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE.parent), str(ROOT / "test/reader_lifecycle")]
from list_source import list_source
from test_popup_resource import definition, replace_once

COMPONENTS = ROOT / "src/components"
RUST = ROOT / "rust/crates"
BOARD = """#pragma once
#include <cstdint>
namespace BoardConfig {
enum class DisplayController { UC8253, SSD1677, UC8179 };
struct Board { int displayWidth, displayHeight; DisplayController displayController; };
inline Board ACTIVE{792, 528, DisplayController::UC8253};
inline bool usesX4BandPath() { return ACTIVE.displayController != DisplayController::UC8253; }
}
"""
FLAGS = ["-std=c++20", "-O2", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DEVICE_X4=1", "-DFREEINK_DRIVER_UC8253_X3=1",
         "-DCONFIG_IDF_TARGET_ESP32C3=1"]
CALLS = """
mod calls {
    include!("calls.rs");
}
"""


def extract(work, edits):
    def source(path):
        text = path.read_text()
        for name, before, after in edits:
            if name == path.name:
                text = replace_once(text, before, after)
        return text

    (work / "BoardConfig.h").write_text(BOARD)
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])
    options = source(COMPONENTS / "OptionPopup.cpp")
    # The world draws from the saved labels, so it reads the class like the widget does.
    (work / "options.inc").write_text("\n".join([
        definition(source(COMPONENTS / "OptionPopup.h"), "class SavedOptionDialog {") + ";",
        definition(options, "std::unique_ptr<SavedOptionDialog> SavedOptionDialog::capture(")]))

    glyph = (RUST / "xp-core/src/glyph/mod.rs").read_text()
    (work / "glyph.inc").write_text("".join(
        "#[repr(C)]\n" + derive + definition(glyph, f"pub struct {name} {{") + "\n"
        for derive, name in (("#[derive(Clone, Copy)]\n", "Clip"), ("", "GlyphTarget"))))
    listing = list_source()
    types = listing[listing.index("type Raw"):listing.index("    fn freeink_x3")] + "}\n"
    # The module is private to the firmware crate there.
    (work / "list.inc").write_text("use core::ffi::c_void;\n" + types.replace("pub(in crate::app)", "pub"))
    (work / "display_source.rs").write_text((RUST / "xp-ffi/src/display/source.rs").read_text())
    (work / "scene.rs").write_text((RUST / "xp-ui/src/scene.rs").read_text())
    epub = RUST / "xp-ffi/src/app/epub"
    (work / "publication.rs").write_text(source(epub / "children/publication.rs") + CALLS)
    page = source(epub / "option_popup/page.rs")
    (work / "page.rs").write_text(replace_once(page, "extern crate alloc;\n", "use std_alloc as alloc;\n"))
    owner = (RUST / "xp-ffi/src/app/stable_owner.rs").read_text()
    (work / "allocate.inc").write_text(definition(owner, "pub(crate) unsafe fn allocate<T>("))
    for name in ("owners.rs", "calls.rs", "physical.rs", "white.rs", "probe.rs", "device.rs"):
        # A path inside a nested module starts at the directory of that module. Name the files in full.
        (work / name).write_text(source(HERE / name).replace('#[path = "', f'#[path = "{work}/'))


def rustc(*args):
    subprocess.run(["rustc", "--edition=2021", "-Dwarnings", *args], check=True, cwd=ROOT / "rust")


def run(work, edits=()):
    extract(work, edits)
    rustc("--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
          work / "device.rs", "-o", work / "libdevice.rmeta")
    library = work / "libprobe.a"
    rustc("--crate-type=staticlib", "-Cpanic=abort", "-Copt-level=2", "-Cdebug-assertions=on", work / "probe.rs", "-o",
          library)
    exe = work / "dictionary"
    subprocess.run([os.environ.get("CXX", "c++"), *FLAGS, "-I", work, "-I", HERE, "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "lib/GfxRenderer", "-I", RUST / "xp-ffi/include", "-I", RUST / "xp-display/include",
                    HERE / "Native.cpp", library, "-ldl", "-pthread", "-o", exe], check=True)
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
                                              "Rust")))
    print(output.splitlines()[-1])
