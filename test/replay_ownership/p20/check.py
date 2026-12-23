"""Compare the native owner of the XTC page on the panel with its Rust owner.

Both sides run the shipping app/epub/xtc/resident.rs. One calls the shipping code of
RustEpubResources.cpp, ResidentImageFrame.cpp, XtcPhysical.cpp and SimpleScreenPresentation.cpp.
The other gets the edits of switch.py, which row 20 makes at its activation, and calls rows.rs.
native.golden keeps the native trace for the time after that.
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

sys.path.insert(0, str(HERE))
from switch import apply

RUST = ROOT / "rust/crates"
XTC = RUST / "xp-ffi/src/app/epub/xtc"
COMPONENTS = ROOT / "src/components"
READER = ROOT / "src/activities/reader"
BOARD = """#pragma once
namespace BoardConfig {
enum class DisplayController { UC8253, SSD1677, UC8179 };
struct Board { int displayWidth, displayHeight; DisplayController displayController; };
inline Board ACTIVE{792, 528, DisplayController::UC8253};
inline bool usesX4BandPath() { return ACTIVE.displayController != DisplayController::UC8253; }
}
"""
FLAGS = ["-std=c++20", "-O2", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DEVICE_X4=1", "-DFREEINK_DRIVER_UC8253_X3=1",
         "-DCONFIG_IDF_TARGET_ESP32C3=1", "-DFREEINK_BAND_ONLY=1"]


def between(text, start, end):
    if text.count(start) != 1:
        raise ValueError(f"Source anchor changed: {start}")
    at = text.index(start)
    return text[at:text.index(end, at)]


def plain(text):
    """Drop the configuration attributes: the host has the values of every configuration."""
    result = re.sub(r"^ *#\[cfg\w*\((?:(?!\)\]$).)*\)\]\n", "", text, flags=re.M | re.S)
    if "#[cfg" in result:
        raise ValueError("A configuration attribute has another form")
    return result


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
    for name in ("ResidentImageFrame", "ReaderActionPresentation"):
        for suffix in (".h", ".cpp"):
            (components / (name + suffix)).write_text(source(COMPONENTS / (name + suffix)))
    for path in (work / "GfxRenderer.h", work / "Logging.h", components / "ListBandPresentation.h"):
        path.write_text('#pragma once\n#include "World.h"\n')
    (work / "esp_memory_utils.h").write_text("#pragma once\n// Labels that start with R stand for text in RAM.\n"
                                             "inline bool esp_ptr_in_drom(const char* text) { return *text != 'R'; }\n")
    (work / "BoardConfig.h").write_text(BOARD)
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    (work / "publication.inc").write_text(between(renderer, "  const PresentationSource* presentationSource() const {", "#endif"))

    listing = source(COMPONENTS / "ListBandPresentation.cpp")
    scope = "ListBandPresentation::"
    (work / "list.cpp.inc").write_text("\n".join(
        ["namespace { constexpr int bandRows = residentpanel::bandRows;", definition(listing, "uint32_t digest("), "}",
         definition(listing, scope + "~"),
         definition(listing, f"struct {scope}Frozen {{") + ";"] +
        [definition(listing, kind + " " + scope + name + "(") for kind, name in (
            ("bool", "releaseDetachedRows"), ("bool", "deliver"), ("bool", "prepare"), ("bool", "collect"),
            ("bool", "freezeResources"), ("bool", "paintRows"), ("uint32_t", "feed"), ("bool", "prepareRaster"),
            ("bool", "install"))]))
    simple = source(COMPONENTS / "SimpleScreenPresentation.cpp")
    physical = source(READER / "XtcPhysical.cpp")
    reader = source(READER / "RustEpubResources.cpp")
    release = definition(simple, "void xp_native_simple_band_release(void* ptr)")
    tail = release[release.rindex("  owner->frame.publishRecord();"):release.rindex("}")].replace("#endif\n", "")
    operations = definition(reader, 'extern "C" bool xp_native_reader_source(void* owner, uint8_t operation)')
    (work / "native.inc").write_text("\n".join([
        definition(simple, "struct SimpleBands {") + ";",
        definition(simple, "void* prepareXtcError(const XpUiScene& scene"),
        "static void releaseFrame(void* ptr) {\n  auto* owner = static_cast<SimpleBands*>(ptr);\n" + tail + "}",
        definition(physical, "bool drawPageError("),
        definition(physical, "void* xtcError(const char* text, void* raw)"),
        definition(reader, "struct XtcSource {") + ";",
        'extern "C" bool xp_native_reader_source(void* owner, uint8_t operation) {\n'
        "  CHECK(!switched || operation == 14);\n  switch (operation) {\n" +
        between(operations, "    case 10: {", "    default:") + "    default:\n      std::abort();\n  }\n}\n"]))

    glyph = (RUST / "xp-core/src/glyph/mod.rs").read_text()
    (work / "glyph.inc").write_text("".join(
        "#[repr(C)]\n" + derive + definition(glyph, f"pub struct {name} {{") + "\n"
        for derive, name in (("#[derive(Clone, Copy)]\n", "Clip"), ("", "GlyphTarget"))))
    scene = (RUST / "xp-ffi/src/app/scene/list.rs").read_text()
    (work / "list.inc").write_text("use core::ffi::c_void;\n" + between(scene, "type Raw = *mut c_void;", "    fn freeink_x3").replace("pub(in crate::app)", "pub") + "}\n")
    boot = (RUST / "xp-ui/src/boot/mod.rs").read_text()
    (work / "overlay.inc").write_text("#[repr(C)]\n#[derive(Clone, Copy, Default)]\n" + definition(boot, "pub struct XtcOverlay {"))
    status = (RUST / "xp-ui/src/reader/status.rs").read_text()
    # The one pointer has no part here. Its type has no default.
    (work / "facts.inc").write_text("#[derive(Clone, Copy, Default)]\n" + replace_once(
        definition(status, "pub struct Facts {"), "    pub bookmark: *const u8,\n", ""))
    scenes = (RUST / "xp-ffi/src/app/scene.rs").read_text()
    (work / "screen.inc").write_text("#[repr(u8)]\n" + plain(definition(scenes, "pub(super) enum SimpleScreen {")).replace("pub(super)", "pub"))
    kinds = (RUST / "xp-ffi/src/app/epub/render_resources/physical.rs").read_text()
    (work / "kind.inc").write_text("#[repr(u8)]\n#[derive(Clone, Copy)]\n" + plain(definition(kinds, "pub(crate) enum Kind {")))
    page = source(XTC / "page.rs")
    methods = "\n".join(definition(page, f"    {name}(") for name in ("fn rendered", "pub(super) fn forget_page"))
    (work / "page.inc").write_text(definition(page, "fn base(") + "\nimpl Session {\n" + plain(methods) + "\n}\n")

    device = (HERE / "device.rs").read_text().replace("page.inc", str(work / "page.inc"))
    resident = source(XTC / "resident.rs")
    # In the firmware xp_ui is a crate.
    rows = replace_once(source(HERE / "rows.rs"), "use xp_ui::", "use crate::xp_ui::")
    for name, text, modules in (("shipping", resident, ""), ("switched", apply(resident), "mod rows;\n")):
        # The sessions live outside app/epub here. The visibility is the only other change.
        text = replace_once(text, "pub(in crate::app::epub::xtc)", "pub")
        text = replace_once(text, "    pub(super) fn resident(", "    pub(in crate::app) fn resident(")
        text = replace_once(text, "\n// Match RustXtcParser", "\n" + modules + "// Match RustXtcParser")
        (app / name).mkdir()
        (app / name / "mod.rs").write_text(text)
        if modules:
            (app / name / "rows.rs").write_text(rows)
        (app / (name + ".rs")).write_text(device.replace("RESIDENT", str(app / name / "mod.rs")))
    (app / "rows.rs").write_text(rows)
    for name in ("probe.rs", "c3.rs"):
        (work / name).write_text((HERE / name).read_text().replace("ROOTED", str(app)).replace("ROOT", str(ROOT)))


def rustc(*args):
    subprocess.run(["rustc", "--edition=2021", *args], check=True, cwd=ROOT / "rust")


def run(work, edits=()):
    extract(work, edits)
    rustc("-Dwarnings", "--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
          work / "c3.rs", "-o", work / "libc3.rmeta")
    library = work / "libprobe.a"
    rustc("--crate-type=staticlib", "-Copt-level=1", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "xtc"
    subprocess.run([os.environ.get("CXX", "c++"), *FLAGS, "-I", work, "-I", HERE, "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "lib/GfxRenderer", "-I", RUST / "xp-ffi/include", HERE / "Native.cpp",
                    library, "-ldl", "-pthread", "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=300)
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
