"""Make a library of the shipping popup layer for a harness. layer.rs tells what it contains."""
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition  # noqa: E402

CRATES = ROOT / "rust/crates"
APP = CRATES / "xp-ffi/src/app"
OVERLAY = APP / "scene/overlay.rs"


def lending(listing):
    """How the last native list lent its rows and its popups. `listing` is the frozen ListBandPresentation.cpp."""
    scope = "ListBandPresentation::"
    return "\n".join((definition(listing, f"constexpr DetachedRows::Operations {scope}WITHOUT_POPUPS{{") + ";",
                      definition(listing, f"bool {scope}popup("), definition(listing, f"inline void {scope}lendRows(")))


def library(work, text=Path.read_text):
    """`text` reads a shipping file, so a harness can seed a defect. Returns the rustc arguments."""
    layer = work / "layer"
    layer.mkdir()
    glyph = (CRATES / "xp-core/src/glyph/mod.rs").read_text()
    (layer / "glyph.inc").write_text("#[repr(C)]\n#[derive(Clone, Copy)]\n" + definition(glyph, "pub struct Clip {") +
                                     "\n#[repr(C)]\n" + definition(glyph, "pub struct GlyphTarget {"))
    (layer / "display_source.inc").write_text("#[repr(C)]\n" + definition(
        (CRATES / "xp-ffi/src/display/source.rs").read_text(), "pub struct DisplaySource {"))
    (layer / "allocate.inc").write_text(definition(
        (APP / "stable_owner.rs").read_text(), "pub(crate) unsafe fn allocate<T>("))
    root = (HERE / "layer.rs").read_text()
    for path in (APP / "presentation_source.rs", APP / "epub/band_geometry.rs", APP / "scene/kept.rs", OVERLAY):
        body = text(path)
        if path == OVERLAY:
            # This host library has native pointers and no reader. Any chapter
            # hint on a plain label is a fault. popup_recording.py tests the hint.
            body = body.replace("size_of::<Item>() == 8", "size_of::<Item>() == 2 * size_of::<usize>()")
            body = body.replace("size_of::<Head>() + size_of::<Layer>() == 44",
                                "size_of::<Head>() + size_of::<Layer>() == 8 * size_of::<usize>()"
                                " + 12usize.next_multiple_of(size_of::<usize>())")
            hint = definition(body, "unsafe fn chapter_back(")
            body = body.replace(hint, 'unsafe fn chapter_back(_: &App, _: &mut Plan) { panic!("unexpected Back") }')
            body += (HERE.parent / "p23/frozen/record.inc").read_text()
        (layer / path.name).write_text(body.replace("use xp_core::", "use crate::xp_core::"))
        assert root.count(f'"/{path.name}"') == 1
        root = root.replace(f'"/{path.name}"', f'"{layer / path.name}"')
    (layer / "layer.rs").write_text(root)
    out = layer / "liblayer.rlib"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=rlib", "--crate-name=layer", "-Cpanic=abort",
                    "-Cdebug-assertions=on", '--cfg=feature="display-uc8253"', layer / "layer.rs", "-o", out],
                   check=True, cwd=ROOT / "rust", env={**os.environ, "WORK": str(layer)})
    return ["--extern", f"layer={out}"]
