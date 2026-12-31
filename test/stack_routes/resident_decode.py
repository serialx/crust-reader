"""The decode of a page picture that no longer has its pixel cache.

ResidentImage::load_overlay (resident.rs) decodes the picture file again below
a dictionary page or a lookup notice. The recorded routes end at a few chosen
calls of that decoder. This walk follows every linked call instead. It takes
the stored callbacks of the decoder from viewer_replay.py and changes the ones
that recovery.rs installs. When the picture file is gone, the decoder reads
the book itself, so a refill opens and searches the ZIP file below the decoder.
Paths are relative to rust/crates/xp-ffi/src/page_render unless qualified.
"""

import json
import re
from collections import defaultdict
from pathlib import Path

from linked import require
import image_files
import text_logs
import viewer_replay as viewer

RUST = Path(__file__).resolve().parents[2] / "rust"
SOURCES = RUST / "crates/xp-ffi/src"
START = "<xp_ffi::page_render::images::resident::ResidentImage>::load_overlay"
RECOVERY = "xp_ffi::page_render::images::resident::recovery::"
OUTPUT, MEMBER = f"<{RECOVERY}Output>::", f"<{RECOVERY}Member>::fill"
OWNER = "xp_ffi::app::epub::book_owner::"
IMAGE_STREAM = OWNER + "queries::image_stream"
ARCHIVE = f"<{OWNER}zip::Archive>::"
NATIVE_JPEG = "xp_native_page_jpeg"
FILE = image_files.SWITCH
OPENERS = ("xp_ffi::page_render::images::decode::render_bitmap", "<xp_ffi::page_render::images::Physical>::open")
# The viewer opens its JPEG with these. render_into() builds a page decoder.
VIEWER_JPEG = ("jpegOpen(", "jpegClose(", "jpegRead(", "jpegSeek(")
PREMISES = (
    ("page_render/images/resident/recovery.rs", "read: out.member.as_ref().map(|_| Output::read as _),"),
    ("page_render/images/resident/recovery.rs", "write: Output::write,"),
    ("page_render/images/resident/recovery.rs", "write_cache: false,"),
    ("page_render/images/resident/recovery.rs", "decode::render_into(&mut io, format, Some(&readback))"),
    ("page_render/images/decode.rs", "if let Some(output) = this.readback { let accepted = (output.write)(output.context, "
                                     "operation, bytes, length);"),
    ("page_render/images/decode.rs", "if let Some(source) = this.readback.filter(|source| source.read.is_some()) { return "
                                     "(source.read.unwrap())(source.context, offset, bytes, length); }"),
    ("page_render/images/jpeg.rs", "let stream = if !decode.viewer { 0 }"),
    ("app/epub/book_owner/queries.rs", "Some(image_stream)"),
)
# These two callbacks ask Physical::scalar only for the time and a pause.
CLOCK = {"progress": "{ let this = &mut *raw.cast::<Self>(); let now = this.physical.scalar(FileOp::Now, 0) as u32;",
         "diagnostic": "{ let this = &mut *raw.cast::<Self>(); if event == image::Diagnostic::RowAllocation as u32"}
LEAF = re.compile(r"leaves\.(\w+)\)\(")


def check_sources(texts=None):
    texts = texts or {path: " ".join((SOURCES / path).read_text().split()) for path, _ in PREMISES}
    for path, text in PREMISES:
        require(texts[path].count(text) == 1, f"Review the picture decode in {path}: {text}")
    decode = texts["page_render/images/decode.rs"]
    for name, start in CLOCK.items():
        at = decode.index(f"unsafe extern \"C\" fn {name}(")
        body = decode[at:decode.find("unsafe extern", at + 1) if name == "progress" else decode.index("impl Drop for Decode", at)]
        require(start in body and set(re.findall(r"FileOp::(\w+)", body)) <= {"Now", "Yield"},
                f"Review the file operations of Decode::{name}")


def bindings(names, traces, source_root=None):
    """The stored callbacks below recovery.rs decode()."""
    def one(start):
        found = [n for n in names if n == start] or [n for n in names if n.startswith(start)]
        require(len(found) == 1, f"Expected one picture leaf {start}: {found}")
        return found[0]

    edges = defaultdict(set)
    for group, caller, target, _ in viewer.bindings(names, traces, source_root):
        if group == viewer.UNDERLAY and caller not in (viewer.READ, viewer.WRITE) \
                and target not in {one(viewer.ANON + n) for n in VIEWER_JPEG}:
            edges[caller].add(target)
    edges[viewer.READ], edges[viewer.WRITE] = {one(OUTPUT + "read")}, {one(OUTPUT + "write")}
    # JpegToFramebufferConverter.cpp, XP_PAGE_JPEG_OPEN: the two readers of the readback.
    lent = {n for n in names if n.startswith(NATIVE_JPEG + "::{lambda(jpeg_file_tag*")}
    require(len(lent) == 2, f"Review the lent JPEG stream: {sorted(lent)}")
    for start in ("JPEGGetMoreData(", "JPEGParseInfo("):
        edges[one(start)] |= lent
    return edges


def book(names, direct, traces, leaves, source_root=None):
    """The ZIP calls that no recorded extraction ends with: the open and the member search."""
    edges = defaultdict(set)
    seen, stack = set(), [IMAGE_STREAM]
    while stack:
        n = stack.pop()
        if n in seen:
            continue
        seen.add(n)
        if not n.startswith((OWNER, "<" + OWNER)):
            continue
        stack.extend(direct[n])
        for _, _, locations in traces.get(n, ()):
            for location in locations:
                path = location.rsplit(":", 1)[0]
                if location.endswith(":?"):
                    continue
                if source_root is None:
                    if not (RUST / path).is_file():
                        continue
                    line = viewer.source_line(location)
                else:
                    if not viewer.crate_path(path):  # Inlined library code outside the firmware.
                        continue
                    line = viewer.source_line(location, source_root)
                # Inlined XpEpubLeaves methods now own the raw logging calls.
                if path.endswith("/app/epub/logging.rs"):
                    found = re.findall(r"\(self\.(log|log_enabled)\)\(", line)
                else:
                    found = LEAF.findall(line)
                if found:
                    require(set(found) <= leaves.keys(), f"Unknown book service {found} in {n}")
                    edges[n].update(leaves[f] for f in found)
                    break
    require({leaves["file_open_read"], leaves["file_read"], leaves["log"]} <= set().union(*edges.values()),
            "The picture stream does not reach the book file")
    return edges


def recorded(rows, start):
    """The recorded endings from one function on."""
    found = {(tuple(r["chain"][r["chain"].index(start):]), r.get("terminal_extra", 0))
             for r in rows.values() if start in r["chain"]}
    require(found, f"No selected route reaches {start}")
    return found


def endings(functions, direct, traces, terminal, walk, size, rows, work, continuations, source_root=None):
    """Return the deepest chain with the picture file, and the one that reads the book."""
    overlays, extractions = recorded(rows, START), recorded(rows, IMAGE_STREAM)
    check_sources()
    edges = bindings(functions, traces, source_root)
    leaves = {r["field"]: r["function"] for r in
              json.loads((work / "linked-epub-leaves.json").read_text())["leaves"] if "function" in r}
    stream = book(functions, direct, traces, leaves, source_root)
    # No operation but these opens carries a path here, see image_files.py.
    plain = image_files.children(direct)
    opened = plain | {n for n in direct[FILE] if n.startswith("HalStorage::openPagePicture(")}

    def descend(n, outgoing):
        return continuations(n, outgoing, terminal, size, set())[None]

    null = descend(FILE, lambda n: plain if n == FILE else direct[n])
    path = descend(FILE, lambda n: opened if n == FILE else direct[n])
    files = {(n, FILE): path if n in OPENERS else null for n in functions if FILE in direct[n]}

    clock = descend(image_files.SCALAR, lambda n: plain & {"millis", "vTaskDelay"} if n == FILE else direct[n])
    files |= {(viewer.DECODE + name, image_files.SCALAR): clock for name in CLOCK}

    # A decoder line uses the registered task's buffer only with a known format.
    def logs(n):
        return (text_logs.LOG,), walk.log_cost(n) - size((text_logs.LOG,))

    def measure(outgoing, root, tails):
        lines = {(n, text_logs.LOG): logs(n) for n in functions if text_logs.LOG in direct[n]
                 and (n.startswith(("xp_native_page_", "logImageDiagnostic(", "logPngDiagnostic(", "logJpegDiagnostic(",
                                    "GifCommon::Source::diagnostic(", viewer.ANON + "pageJpegOpen(",
                                    viewer.ANON + "logJpegDiagnostic(")))}
        return continuations(root, outgoing, terminal, size, set(), None, lines | files | tails)[None]

    def zip_calls(n):
        return direct[n] | stream[n]

    book_tail = max([*extractions, continuations(IMAGE_STREAM, zip_calls, terminal, size, set())[None]],
                    key=lambda pair: size(pair[0]) + pair[1])

    def decode(n):
        # Output::write owns every write, so the cache file stays closed.
        return (direct[n] | edges[n]) - ({viewer.DECODE + "cache_op", "xp_native_page_image_write"}
                                         if n == viewer.WRITE else set())

    recorded_file = {walk.settled(*pair) for pair in overlays}
    with_file = measure(lambda n: set() if n == MEMBER else decode(n), START, {})
    with_book = measure(lambda n: {IMAGE_STREAM} if n == MEMBER else decode(n), START, {(MEMBER, IMAGE_STREAM): book_tail})
    deepest = max([*recorded_file, with_file], key=lambda pair: size(pair[0]) + pair[1])
    return deepest, with_book
