"""Stored calls of the image viewer on the linked X3 image.

The viewer paints, loads and decodes through function pointers. The linked
graph has no edge for such a call, so a replay below a popup would lose the
decoder. Bind each pointer to the one function that the source stores in it.
A viewer or decoder function with an indirect call and no entry here stops
the audit.
"""

import re

from linked import require

UNDERLAY = "ViewerUnderlay"
REPLAY = "xp_viewer_underlay_replay"
SLOT = UNDERLAY + ".PresentationSource.replay"
DEVICE = "xp_ffi::app::viewer::device::"
POPUP = f"<{DEVICE}bands::Underlay>::popup"
LOAD = DEVICE + "bands::load"
ANON = "(anonymous namespace)::"
LEAF = "XP_VIEWER_PHYSICAL::{lambda("
DECODE = "<xp_ffi::page_render::images::decode::Decode>::"
JPEG = "<xp_ffi::page_render::images::jpeg::Jpeg>::"
PROBE = "<xp_ffi::page_render::images::jpeg::Probe>::"
FRAME = "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)"
STREAM = LEAF + "void*, unsigned long, unsigned char const*, unsigned int)"

# viewer/device.rs (Leaves) and src/activities/util/ViewerPhysical.cpp.
PAINTERS = (
    (f"<{DEVICE}rows::Image>::paint", (LEAF + "ViewerPage*, XpGlyphTarget const*",), "device.rs:"),
    (f"<{DEVICE}passes::Passes>::paint", (LEAF + "ViewerPage*, XpGlyphTarget const*",), "device.rs:"),
    (f"core::ptr::drop_glue::<{DEVICE}rows::Image>", (LEAF + "ViewerPage*)",), "device.rs:"),
    ("ViewerImagePresentation::paintImage(", ("xp_viewer_packed_rows",), "ViewerImagePresentation.cpp:"),
)
READ, WRITE, LOG = DECODE + "read", DECODE + "write", DECODE + "diagnostic"
SERVICES = (READ, WRITE, LOG, DECODE + "target", DECODE + "progress")
# decode.rs (render_bitmap, probe_context), jpeg.rs and
# JpegToFramebufferConverter.cpp (xp_native_page_jpeg). One entry gets every
# pointer that its callers store in the same record.
LOADERS = (
    (f"<{DEVICE}Bitmap>::open", (ANON + "openBitmap(",), "device.rs:"),
    (DEVICE + "probe", (ANON + "fitImage(",), "device.rs:"),
    (DEVICE + "bands::reopen", (LEAF + "ViewerBitmap*)#4}",), "device.rs:"),
    (f"<{DEVICE}bands::Page>::allocate", (ANON + "pack(",), "bands.rs:"),
    (f"<{DEVICE}bands::Page>::generation", (LEAF + "ViewerPage const*)",), "bands.rs:"),
    (f"core::ptr::drop_glue::<{DEVICE}bands::Page>", (LEAF + "ViewerPage*)",), "bands.rs:"),
    ("PlacedSleepBitmap::read(",
     ("ViewerImagePresentation::readPlacedBitmap(Bitmap&, PlacedSleepBitmap const&)::{lambda",),
     "ViewerImagePresentation.cpp:"),
    # The viewer stores no reader (images.rs, viewer), so read uses the file.
    (WRITE, (STREAM,), "decode.rs:"),
    (STREAM, ("ViewerImagePresentation::writeStream(",), "ViewerPhysical.cpp:"),
    ("xp_book_jpeg", (JPEG + "operation", JPEG + "diagnostic", PROBE + "operation", PROBE + "diagnostic"),
     "book_parser.rs:"),
    ("JPEGDEC::open(char const*, void* (*)(char", (ANON + "jpegOpen(", ANON + "pageJpegOpen("), "JPEGDEC.cpp:"),
    ("JPEGDEC::close()", (ANON + "jpegClose(", ANON + "pageJpegClose("), "JPEGDEC.cpp:"),
    ("JPEGGetMoreData(", (ANON + "jpegRead(", ANON + "pageJpegRead("), "jpeg.inl:"),
    ("JPEGParseInfo(", (ANON + "jpegRead(", ANON + "pageJpegRead(", ANON + "jpegSeek(", ANON + "pageJpegSeek("),
     "jpeg.inl:"),
    ("DecodeJPEG(", (ANON + "readerJpegDraw(",), "jpeg.inl:"),
    ("xp_png_dimensions", (READ,), "png.rs:"),
    ("xp_png_render", SERVICES, "png.rs:"),
    ("xp_ffi::png::decode_rows", (*SERVICES, "xp_ffi::png::render::<xp_ffi::png::Services>::{closure#0}"), "png.rs:"),
    ("xp_gif_frame", (READ, LOG, DECODE + "progress"), "gif.rs:"),
    ("xp_gif::header", (READ, LOG, DECODE + "progress"), "gif.rs:"),
    ("xp_gif::decode", (READ, LOG, DECODE + "progress", "<xp_ffi::gif::Frame as xp_gif::Rows>::row"), "gif.rs:"),
    ("<xp_gif::Codes>::refill", (READ,), "lib.rs:"),
)
# The generic image and PNG steps hold one Services record of decode.rs. The
# compiler can inline Pipeline::row into the row closure of xp_ffi::png::render.
GENERIC = re.compile(r"<?xp_core::(?:png|image)::.*::<xp_ffi::(?:png::Services|image::Callbacks)>$"
                     r"|xp_ffi::png::render::<xp_ffi::png::Services>::\{closure#0\}$")
CHECKED = re.compile(r"<?xp_core::(?:png|image)::|<?xp_gif|xp_gif|xp_png|<?xp_ffi::(?:png|gif|image)::|xp_book_jpeg"
                     r"|JPEG|DecodeJPEG|<xp_ffi::app::viewer::|ViewerImagePresentation::|ViewerPage::")
# A match compiled to a jump table, not a call.
TABLES = {JPEG + "operation", READ}


def bindings(names, traces):
    """Yield (group or None, caller, target, source) for every stored call."""
    def one(start):
        found = [n for n in names if n == start] or [n for n in names if n.startswith(start)]
        require(len(found) == 1, f"Expected one viewer leaf {start}: {found}")
        return found[0]

    for caller, targets, source in PAINTERS:
        for target in targets:
            yield None, one(caller), one(target), source
    for caller, targets, source in LOADERS:
        for target in targets:
            yield UNDERLAY, one(caller), one(target), source
    for caller in sorted(n for n in names if GENERIC.match(n) and traces.get(n)):
        for target in SERVICES:
            yield UNDERLAY, caller, one(target), ".rs:"


def check(direct, traces, edges):
    """Every indirect call below a viewer load needs a binding."""
    seen, stack = set(), [LOAD]
    while stack:
        n = stack.pop()
        if n in seen:
            continue
        seen.add(n)
        bound = edges.get(n, ())
        require(bound or n in TABLES or not CHECKED.match(n) or not traces.get(n), f"Unbound viewer call in {n}")
        stack.extend(direct.get(n, ()))
        stack.extend(bound)
    require(READ in seen and JPEG + "operation" in seen, "The viewer load does not reach its decoder")


def private(blocks):
    """Only Underlay::popup can lend this replay.

    viewer/device/bands.rs builds the Source on the stack of Underlay::popup
    and passes it to xp_native_popup_band. drawSourcePopup (BaseTheme.cpp)
    refuses its fallback for a provided source, and no publication takes the
    pointer. So a stored replay call from another chain cannot reach it.
    """
    users = {n for n, body in blocks.items() if f"<{REPLAY}>" in body and n != REPLAY}
    require(users == {POPUP}, f"Review users of {REPLAY}: {sorted(users)}")


def exclusion(chain, target):
    if target == REPLAY and POPUP not in chain:
        return "viewer-local-source"
    return None
