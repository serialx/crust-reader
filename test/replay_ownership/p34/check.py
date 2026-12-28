"""Compare app/scene/shown.rs with the C++ text that it replaced.

It shows the border of a saved screenshot, sends a kept screen again and gives the panel the picture
that quick resume saved (scene/shown/saved.rs). Both owners run in one
scripted world: each kind of screen, panel, orientation and polarity, a refused strip, target or
install, rows that fail, a wrong panel request and an update whose baseline is still pending.
The traces hold every band with its bytes, the refreshes, the publication and the detach.
With --faults, also check that seeded defects in the shipping text fail.
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE.parent), str(ROOT / "test/reader_lifecycle")]
from p20.check import BOARD
from test_popup_resource import definition, replace_once

APP = ROOT / "rust/crates/xp-ffi/src/app"
GLYPH = ROOT / "rust/crates/xp-core/src/glyph/mod.rs"
X3_ONLY = '    #[cfg(feature = "display-uc8253")]\n'
FAULTS = (
    ("the border stays", "(*frame).border = None;", ""),
    ("the first band is not painted again", "(*frame).first = false;\n    let mut cleanup", "let mut cleanup"),
    ("no wait between the refreshes", "    delay();\n", "    let _ = delay;\n"),
    ("the second refresh is fast", "Refresh::Half", "Refresh::Fast"),
    ("no cleanup before the second refresh", "    app.epub.operation(&cleanup);\n", "    let _ = &cleanup;\n"),
    ("cleanup lends the source again", "cleanup.value = 1;", "cleanup.value = 0;"),
    ("the screen is not published after the flash",
     "xp_native_source_publish(shown.cast());", "let _ = shown;"),
    ("the redrawn screen is not published",
     "xp_native_source_publish(redraw.shown.cast());", "let _ = redraw.shown;"),
    ("a pending update refuses the border", "        xp_native_screen_replace_pending(source)", "        app.epub.source(source)"),
    ("a redraw replaces a pending update", "|source| app.epub.source(source)", "|source| xp_native_screen_replace_pending(source)"),
    ("the frame stays installed", "        if self.installed {", "        if false {"),
    ("a refused install starts a refresh", "        self.installed\n    }", "        self.installed || true\n    }"),
    ("rows are not inverted", "        if self.inverted {", "        if false {"),
    ("failed rows reach the panel", "            return false;\n        }\n        if let Some(border)",
     "        }\n        if let Some(border)"),
    ("a refused band is not abandoned", "        freeink_x3_abandon_band();\n", ""),
    ("a wrong address is accepted", "    if out != frame.strip.as_ptr()\n        || ", "    if "),
    ("the border is one pixel wide", "const WIDTH: i32 = 2;", "const WIDTH: i32 = 1;"),
    ("a page in another target is accepted", "            || t.strip != 0\n", ""),
    ("the saved picture has no fallback", "xp_native_screen_seed(pixels);", "xp_native_screen_seed(ptr::null());"),
    ("the saved picture stays the source", "    xp_native_source_publish(ptr::null());\n", ""),
    ("the saved picture repeats its first band", ".add(y as usize * stride)", ".add(y as usize * 0)"),
    ("gray planes do not count", "    frame.first = false;\n    frame.calls += 1;\n    if !frame.paint", "    frame.first = false;\n    if !frame.paint"),
)


def common(work):
    """Everything except the file under test."""
    popup = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = popup.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(popup[start:popup.index("#endif", start)])
    rotate = definition((ROOT / "lib/GfxRenderer/GfxRenderer.cpp").read_text(), "static inline void rotateCoordinates(")
    (work / "rotate.inc").write_text(rotate + "\n")
    frame = (ROOT / "src/components/ResidentImageFrame.cpp").read_text()
    (work / "frame.inc").write_text(frame[frame.index("namespace {"):frame.rindex("#endif")])
    (work / "border.inc").write_text(
        "namespace screenshot { XpUiRect border(const GfxRenderer&); }\n" +
        definition((ROOT / "src/util/ScreenshotBands.cpp").read_text(), "XpUiRect screenshot::border(") + "\n")
    reader = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    (work / "leaves.inc").write_text("\n".join(definition(reader, f'extern "C" {name}(') for name in (
        "void xp_native_source_publish", "bool xp_native_screen_replace_pending", "void xp_native_screen_seed")) + "\n")
    (work / "ShownScreen.inc").write_text((HERE.parent / "reference/ShownScreen.inc").read_text())
    (work / "GfxRenderer.h").write_text("#pragma once\n")
    (work / "BoardConfig.h").write_text(BOARD)

    rust_probe(work)
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-Wall", "-Wextra", "-Wno-unused-parameter", "-Wno-sign-compare",
                    "-Wno-missing-field-initializers", "-fsanitize=address,undefined", "-DFREEINK_DEVICE_X3=1",
                    "-DFREEINK_DEVICE_X4=1", "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
                    "-DFREEINK_BAND_ONLY=1", "-I", work, "-I", ROOT / "src", "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "lib/Memory", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-c", HERE / "Shown.cpp", "-o", work / "world.o"], check=True)


def rust_probe(work):
    types = (APP / "presentation_source.rs").read_text()
    # The host check has no board features.
    (work / "source.rs").write_text(replace_once(types, X3_ONLY, ""))
    glyph = GLYPH.read_text()
    fill = definition(glyph, "    pub fn fill(&mut self")
    (work / "glyph.rs").write_text("\n".join((
        "#[repr(C)]\n#[derive(Clone, Copy)]", definition(glyph, "pub struct Clip {"),
        "#[repr(C)]", definition(glyph, "pub struct GlyphTarget {"),
        definition(glyph, "impl GlyphTarget {"), definition(glyph, "pub struct Surface<'a> {"),
        "impl<'a> Surface<'a> {", definition(glyph, "    pub fn new(target: &'a GlyphTarget"), fill, "}",
        definition(glyph, "fn apply("))))
    (work / "probe.rs").write_text(
        (HERE / "probe.rs").read_text().replace("WORK", str(work)).replace("ROOT", str(ROOT)))


def run(work, name, fault=None):
    """Build the files under test and run all cases. A fault edits the text of one file first."""
    texts = {"shown.rs": (APP / "scene/shown.rs").read_text(), "saved.rs": (APP / "scene/shown/saved.rs").read_text()}
    if fault:
        key = "shown.rs" if fault[0] in texts["shown.rs"] else "saved.rs"
        texts[key] = replace_once(texts[key], *fault)
    sources, probe = work / f"{name}.sources", work / f"{name}.rs"
    sources.mkdir()
    for key, text in texts.items():
        (sources / key).write_text(text)
    source = sources / "shown.rs"
    probe.write_text((work / "probe.rs").read_text().replace(str(work / "shown.rs"), str(source)))
    archive, exe = work / f"{name}.a", work / name
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-Copt-level=1",
                    "-Awarnings" if fault else "-Dwarnings", probe, "-o", archive], check=True, cwd=ROOT / "rust",
                   env={**os.environ, "RUSTC_BOOTSTRAP": "1"})
    subprocess.run([os.environ.get("CXX", "c++"), "-fsanitize=address,undefined", work / "world.o", archive, "-ldl",
                    "-pthread", "-o", exe], check=True)
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=120)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        work = Path(directory).resolve()
        common(work)
        result = run(work, "shown")
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            with ThreadPoolExecutor(4) as pool:
                results = pool.map(lambda i: run(work, f"fault{i}", FAULTS[i][1:]).returncode, range(len(FAULTS)))
                accepted = [fault[0] for fault, code in zip(FAULTS, results) if not code]
            if accepted:
                raise SystemExit("Accepted: " + ", ".join(accepted))
            print(f"Rejected {len(FAULTS)} seeded faults")
