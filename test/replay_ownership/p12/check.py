"""Run the Rust update binding through native recording, delivery and sleep copy."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p03.check import H9, definition, fixture, replace_once


def build(work):
    app = ROOT / "rust/crates/xp-ffi/src/app"
    updates = app / "updates"
    simple = (ROOT / "src/components/SimpleScreenPresentation.cpp").read_text()
    canvas = (ROOT / "src/activities/settings/UpdateCanvas.cpp").read_text()
    gfx = (ROOT / "lib/GfxRenderer/GfxRenderer.cpp").read_text()
    fake = replace_once(fixture(work), "bool install() { return true; }", """
        bool install() { return scenario != "install"; }
        bool progressWindow(XpUiRect, uint32_t);
        static uint32_t previousProgress(const GfxRenderer&, const Receipt&);
        const uint8_t* preparedBand(int first, int rows) { return data + first * 4; }
        int popupCount = 0;
        static constexpr int bandRows = 2;
        """)
    fake = replace_once(fake, "using Orientation = int;", """
        using Orientation = int;
        enum { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
        struct AlignedMemRect { uint16_t x{}, y{}, w{}, h{}; bool valid{}; };
        AlignedMemRect alignedWindow(int, int, int, int) const;
        auto displayedSource() const { return current; }
        """)
    (work / "fixture.inc").write_text(fake)
    listing = (ROOT / "src/components/ListBandPresentation.cpp").read_text()
    window = definition(listing, "bool ListBandPresentation::progressWindow(")
    # H9's history is the recording slot. Give the checksum a 32 x 4 panel.
    window = window.replace("recording", "history").replace("residentpanel::stride()", "4")
    window = replace_once(window, "residentpanel::height()", "4")
    (work / "window.inc").write_text("\n".join([
        definition(gfx, "static inline void rotateCoordinates("),
        "using AlignedMemRect = GfxRenderer::AlignedMemRect;",
        definition(gfx, "static AlignedMemRect screenRectToAlignedMemRect("),
        definition(listing, "uint32_t ListBandPresentation::previousProgress("), window]))
    (work / "update.inc").write_text("\n".join([
        definition(simple, "struct SimpleDelivery {") + ";",
        definition(simple, "struct SimpleBinding {") + ";",
        canvas[canvas.index("bool UpdateCanvas::freeze("):canvas.index("\n#endif\nXpUiRect UpdateCanvas::progressRegion")],
        definition(canvas, "bool prepareUpdateBands("),
        'extern "C" {', definition(canvas, "void xp_update_lock("), definition(canvas, "void xp_update_unlock("), "}"]))
    (work / "prepare.inc").write_text(definition(simple, "if (screen == XP_SIMPLE_UPDATE)"))
    model = (updates / "mod.rs").read_text()
    binding = (app / "startup/replay.rs").read_text()
    (work / "binding.rs").write_text(binding[binding.index("#[repr(C)]\npub(in crate::app) struct Binding"):
                                             binding.index("const _: ()")])
    (work / "checks.rs").write_text("\n".join([
        definition(model, "impl Drop for Lock"),
        definition((updates / "paint.rs").read_text(), "fn repeat_progress("),
        definition((app / "catalog/shell/paint.rs").read_text(), "fn progress_receipt(")]))
    (work / "app").mkdir()
    (work / "app/replay.rs").write_text((updates / "replay.rs").read_text())
    (work / "scene.rs").write_text((ROOT / "rust/crates/xp-ui/src/scene.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())
    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort",
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_BAND_ONLY=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", ROOT / "src/components",
                    "-I", work, "-I", H9, HERE / "Update.cpp", lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
