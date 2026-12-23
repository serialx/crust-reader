"""Stored calls of the image viewer on the linked X3 image.

The viewer paints, loads and decodes through function pointers. The linked
graph has no edge for such a call, so a replay below a popup would lose the
decoder. Bind each pointer to the one function that the source stores in it.
A viewer or decoder function with an indirect call and no entry here stops
the audit. A PNG, GIF or pixel step gets only the callbacks that its own
calls use.
"""

import re
from functools import cache
from pathlib import Path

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
)
# These steps hold the record of decode.rs (render_bitmap, probe_context):
# png::Services, png::Input, gif::Input or image::Callbacks.
STEPS = ("xp_png_dimensions", "xp_png_render", "xp_ffi::png::decode_rows", "xp_gif_frame", "xp_gif::header",
         "xp_gif::decode", "<xp_gif::Codes>::refill")
# Each method of the record calls one field (xp-ffi/src/png.rs, gif.rs and
# image.rs). The compiler inlines the method, and the debug line of the call
# still names it.
METHOD = re.compile(r"<xp_ffi::(?:png::(?:Services|Input)|gif::Input|image::Callbacks) as "
                    r"(?:xp_core::(?:png::Source|png::bmp::Output|image::Sink|image::cache::ByteSink)|xp_gif::Read)>::(\w+)")
FIELDS = {"read": READ, "diagnostic": LOG, "image_diagnostic": LOG, "open": WRITE, "write": WRITE, "close": WRITE,
          "abort": WRITE, "target": DECODE + "target", "progress": DECODE + "progress", "yield_rows": DECODE + "progress",
          "poll": DECODE + "progress"}
# Calls through a trait object have no inlined method. The source line names it.
TRAIT = re.compile(r"\b(?:self\.input|codes\.input|sink)\.(\w+)\(")
OBJECTS = {"read": READ, "diagnostic": LOG, "poll": DECODE + "progress",
           "row": "<xp_ffi::gif::Frame as xp_gif::Rows>::row"}
ROWS = "xp_ffi::png::render::<xp_ffi::png::Services>::{closure#0}"
RUST = Path(__file__).resolve().parents[2] / "rust"
# The generic image and PNG steps hold one Services record of decode.rs. The
# compiler can inline Pipeline::row into the row closure of xp_ffi::png::render.
GENERIC = re.compile(r"<?xp_core::(?:png|image)::.*::<xp_ffi::(?:png::Services|image::Callbacks)>$"
                     r"|xp_ffi::png::render::<xp_ffi::png::Services>::\{closure#0\}$")
CHECKED = re.compile(r"<?xp_core::(?:png|image)::|<?xp_gif|xp_gif|xp_png|<?xp_ffi::(?:png|gif|image)::|xp_book_jpeg"
                     r"|JPEG|DecodeJPEG|<xp_ffi::app::viewer::|ViewerImagePresentation::|ViewerPage::")
# A viewer load decodes to its Packed page or only probes the size. The
# Packed output lends its stream, so write returns before the cache file.
VIEWER = "xp_ffi::page_render::images::viewer"
UNUSED = {WRITE: (DECODE + "cache_op", "xp_native_page_image_write")}
OUTPUTS = (
    ("images.rs", "ViewerOutput::Packed(context, write) => Some(decode::Readback { context, write, read: None, size: 0, }),"),
    ("images.rs", "decoder.readback = sink.as_ref(); let ok = if matches!(output, ViewerOutput::Probe) {"),
    ("images/decode.rs", "if let Some(output) = this.readback { let accepted = (output.write)(output.context, operation, "
                         "bytes, length);"),
    ("images/decode.rs", "this.written = operation == 2 && accepted; return accepted; } match operation {"),
)
# A match compiled to a jump table, not a call.
TABLES = {JPEG + "operation", READ}


@cache
def source_line(location):
    path, line = location.split(" ")[0].rsplit(":", 1)
    return (RUST / path).read_text().splitlines()[int(line) - 1].strip()


def step_targets(functions, locations):
    """The callbacks that one indirect call of a decoder step can reach."""
    inner, location = functions[0], locations[0]
    method = METHOD.fullmatch(inner)
    if method:
        require(method[1] in FIELDS, f"Unknown decoder callback {inner}")
        return (FIELDS[method[1]],)
    if inner.startswith("<&mut dyn for<'a> core::ops::function::FnMut<(xp_core::image::Row<'a>, usize)"):
        return (ROWS,)
    if location.endswith(":?"):
        return SERVICES  # Merged calls keep no line. Charge the whole record.
    text = source_line(location)
    if re.fullmatch(r"(?:let .+ = )?match [\w.]+ \{", text):
        return ()  # A jump table: the line has no call.
    method = TRAIT.search(text)
    require(method and method[1] in OBJECTS, f"Unknown decoder callback in {inner} at {location}: {text}")
    return (OBJECTS[method[1]],)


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
    for caller in sorted({one(n) for n in STEPS} | {n for n in names if GENERIC.match(n) and traces.get(n)}):
        require(traces.get(caller), f"Missing decoder calls in {caller}")
        for _, functions, locations in traces[caller]:
            for target in step_targets(functions, locations):
                yield UNDERLAY, caller, one(target), locations[0]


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


def packed(direct, edges, sources=None):
    """Prove that write never reaches the cache file below a viewer load."""
    sources = sources or {path: " ".join((RUST / "crates/xp-ffi/src/page_render" / path).read_text().split())
                          for path, _ in OUTPUTS}
    for path, text in OUTPUTS:
        require(sources[path].count(text) == 1, f"Review the viewer output in {path}")
    seen, stack = set(), [LOAD]
    while stack:
        n = stack.pop()
        if n not in seen:
            seen.add(n)
            stack.extend((direct.get(n, set()) | edges.get(n, set())) - set(UNUSED.get(n, ())))
    # bands.rs (load) passes Packed and device.rs (probe) passes Probe. Both
    # files are pinned in replay-owners.sha256. Cover has its own caller.
    users = {n for n in seen if VIEWER in direct.get(n, ())}
    require(users == {LOAD, DEVICE + "probe"}, f"Review viewer outputs of {sorted(users)}")
    for caller, targets in UNUSED.items():
        require(caller in seen and set(targets) <= direct[caller], f"Review the unused calls of {caller}")
    return {n: set(targets) for n, targets in UNUSED.items()}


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
