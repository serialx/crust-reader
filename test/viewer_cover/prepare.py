"""Extract executable bodies for the live side. Never refresh the reference here."""
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SDK = "freeink-sdk/libs/hardware/SDCardManager/src/SDCardManager.cpp"
FFI = "rust/crates/xp-ffi/src/"


def span(text, start, stop):
    pos = text.index(start)
    return text[pos:text.index(stop, pos)]


def body(text, start, indent=""):
    end = "\n" + indent + "}"
    return span(text, start, end) + end + "\n"


def slices(read):
    gfx = "lib/GfxRenderer/"
    yield "viewer.inc", span(read("src/activities/util/ViewerPhysical.cpp"), "const XpViewerPhysical XP_VIEWER_PHYSICAL", "\n};") + "\n};\n"
    yield "abi.inc", read(FFI + "../include/xp_viewer_physical.h").split("class HalFile;", 1)[1].lstrip()
    yield "modes.inc", span(read("src/CrossPointSettings.h"), "  enum SLEEP_SCREEN_MODE", "  enum SLEEP_SCREEN_COVER_FILTER")
    yield "orientation.inc", span(read(gfx + "GfxRenderer.h"), "  enum Orientation {", "\n  };") + "\n  };\n"
    renderer = read(gfx + "GfxRenderer.cpp")
    yield "screen.inc", body(renderer, "int GfxRenderer::getScreenWidth()") + body(renderer, "int GfxRenderer::getScreenHeight()")
    yield "bitmap.inc", (
        span(read(gfx + "Bitmap.h"), "#pragma pack(push", "\nenum class BmpReaderError")
        + span(read(gfx + "BitmapHelpers.h"), "enum class BmpRowOrder", "\n")
        + "\n" + body(read(gfx + "BitmapHelpers.cpp"), "void createBmpHeader(")
    )
    yield "array.inc", body(read("lib/Memory/Memory.h"), "template <typename T>\n  requires std::is_unbounded_array_v")
    sd = read(SDK)
    yield "sd.inc", "".join(body(sd, "bool SDCardManager::" + decl) for decl in (
        "recoverWrittenFile(", "replaceFile(", "openFileForRead(const char* moduleName, const char*",
        "openFileForWrite(const char* moduleName, const char*"))
    hal = read("lib/hal/HalStorage.cpp")
    yield "hal.inc", (span(hal, "class HalFile::Impl {", "\nHalFile::HalFile()")
                        + body(hal, "bool HalStorage::openFileForRead(const char* moduleName, const char*")
                        + body(hal, "bool HalStorage::openFileForWrite(const char* moduleName, const char*"))
    viewer = FFI + "app/viewer/"
    yield "cover.rs", read(viewer + "cover.rs")
    device = read(viewer + "device.rs")
    yield "writer.rs", (span(device, "type Raw =", "fn app()") + body(device, "fn overlay()")
                        + body(device, "fn error(") + body(device, "fn size()")
                        + span(device, "fn probe(", "\n\nstruct Screen {") + "\n")
    yield "save.rs", (body(device, "    fn save(&self,", "    ")
                      + body(read(viewer + "device/bands.rs"), "    pub(super) fn save_bands(", "    "))
    yield "invalidate.rs", body(read(FFI + "library/cache.rs"), "pub(crate) fn sleep_image_changed(")
    core = "rust/crates/xp-core/src/image/"
    yield "pixels.rs", span(read(core + "cache.rs"), "#![forbid", "\n\n#[cfg(test)]") + "\n"
    yield "diagnostic.rs", body(read(core + "mod.rs"), "#[repr(u32)]\n#[derive(Clone, Copy)]\npub enum Diagnostic")
    images = read(FFI + "page_render/images.rs")
    yield "images.rs", span(images, "#[repr(C)]\n#[derive(Default)]\npub(crate) struct ViewerSize", "\n/// # Safety\n/// The native adapter lends")


def change(src, name, before, after):
    if src[name].count(before) != 1:
        raise ValueError("Missing or ambiguous mutation in " + name + ": " + before)
    src[name] = src[name].replace(before, after)


def plant(src):
    def cpp(a, b):
        change(src, "viewer.inc", a, b)

    cpp("float(sh) / h), 1.0f)", "float(sh) / h), fault == 1 ? 2.0f : 1.0f)")
    cpp("1.0f - screen / ratio", "1.0f - screen / ratio + (fault == 2 ? 0.01f : 0.0f)")
    cpp("[]>(COPY_BUFFER_SIZE)", "[]>(COPY_BUFFER_SIZE + (fault == 3))")
    cpp("outFile.close();", "if (!outFile.close() && fault == 4) success = false;")
    cpp("if (!success) Storage.remove(tmp)", "if (!success && fault != 5) Storage.remove(tmp)")
    cpp('''*shortage = true;
    LOG_ERR("BMP", "OOM: sleep cover''', '''*shortage = fault != 6;
    LOG_ERR("BMP", "OOM: sleep cover''')
    change(src, "cover.rs", "out.invalidate(dest);", "if !crate::bad(7) { out.invalidate(dest); }")
    cpp("BmpRowOrder::TopDown", "fault == 8 ? BmpRowOrder::BottomUp : BmpRowOrder::TopDown")
    cpp("  if (output.write(&header,", """  uint8_t palette[16];
  memcpy(palette, GRAYSCALE_PALETTE, 16);
  if (fault == 9) ++palette[4];
  if (output.write(&header,""")
    cpp("output.write(GRAYSCALE_PALETTE,", "output.write(palette,")
    cpp("  for (int y = 0;", "  if (fault == 10 && bmpRowBytes > pixelRowBytes) row[pixelRowBytes] = 42;\n  for (int y = 0;")
    cpp("*keepBmpTemp = true;", "*keepBmpTemp = fault != 11;")
    change(src, "cover.rs", "out.custom_mode();", "if crate::bad(12) { out.save_settings(); }\n            out.custom_mode();")
    change(src, "cover.rs", "if bands =>", "if bands && !crate::bad(13) =>")
    change(src, "writer.rs", "probe(path, true)?", "probe(path, !crate::bad(14))?")
    cpp("static_cast<int>(h * scale)", "static_cast<int>(h * scale + (fault == 15 ? 0.5f : 0.0f))")


def prepare(side, folder):
    if side == "live":
        src = dict(slices(lambda path: (ROOT / path).read_text()))
    elif side in ("reference", "planted"):
        src = {p.stem: p.read_text() for p in (HERE / "frozen").glob("*.txt")}
        if side == "planted":
            plant(src)
    else:
        raise ValueError("unknown side " + side)
    folder.mkdir(parents=True, exist_ok=True)
    if side == "live":
        import live
        live.prepare(folder)
        src["writer.rs"] = (HERE / "Live.rs").read_text() + src["writer.rs"]
        src["viewer.inc"] += """
#include "loans.inc"
struct ScreenSize { int width, height; };
extern "C" ScreenSize geometry() { return {renderer.getScreenWidth(), renderer.getScreenHeight()}; }
extern "C" uint8_t mode() { return SETTINGS.sleepScreen; }
extern "C" uint8_t crop() { return SETTINGS.sleepScreenCoverMode; }
extern "C" void set_mode(uint8_t value) { SETTINGS.sleepScreen = value; }
"""
    # Tag just the two nothrow allocation domains. Keep the actual initializers.
    change(src, "array.inc", "new (std::nothrow)", "new (BufferRequest{})")
    src["hal.inc"] = src["hal.inc"].replace("new (std::nothrow)", "new (HandleRequest{})")
    # The native host runs both shipping save paths, with a per-case panel.
    condition = "crust_shipping" if side == "live" else 'target_os = "none"'
    change(src, "save.rs", f'        #[cfg(all(feature = "display-uc8253", {condition}))]\n', "")
    change(src, "save.rs", "pub(super) fn save_bands", "fn save_bands")
    src["save.rs"] = "impl Screen<'_> {\n" + src["save.rs"] + "}\n"
    change(src, "pixels.rs", "#[optimize(speed)]", "")
    change(src, "cover.rs", "fn write(", "fn write_inner(")
    for name, text in src.items():
        (folder / name).write_text(text)
    caller = (HERE / "Caller.rs").read_text()
    if side == "live":
        caller = caller.replace("unsafe fn show(&self)", "unsafe fn show(&mut self)")
        caller = caller.replace("struct Runtime {", "struct Runtime { display_geometry: extern \"C\" fn() -> ScreenSize,")
        caller = caller.replace("runtime: Runtime {", "runtime: Runtime { display_geometry: geometry,")
    (folder / "lib.rs").write_text(caller)


if __name__ == "__main__":
    prepare(sys.argv[1], Path(sys.argv[2]))
