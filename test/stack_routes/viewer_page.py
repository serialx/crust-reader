"""The image viewer as the stored source, on the linked X3 image.

The renderer keeps xp_viewer_replay with the record of the open viewer
(app/viewer/device/bands.rs). The record names one base. A dialog or a white
page uses a composed list frame, built as for a popup of the viewer (viewer_replay.py).
An image and an error page go below the shared action labels (replay_reader.py).
Each base is one arm. A route never mixes them.
Paths are relative to rust/crates/xp-ffi/src unless qualified.
"""

from collections import namedtuple
import re

from linked import _elf_words, require
import viewer_replay as viewer

GROUP = "Viewer"
ROOT = "xp_viewer_replay"
SLOT = GROUP + ".PresentationSource.replay"
FRAME, IMAGE, ERROR = ARMS = ("frame", "image", "error")
SCREEN = f"<{viewer.DEVICE}Screen>::"
RECORD = f"<{viewer.DEVICE}bands::Record>::"
BARE, REMEMBER = RECORD + "bare", RECORD + "remember"
DELIVER = f"<{viewer.DEVICE}bands::Underlay>::deliver"
HINTS = f"<{viewer.DEVICE}bands::Page>::hints"
# The one-line Page::hints wrapper may inline into its callers instead of absorbing pages::hints.
PAGE_HINTS = viewer.DEVICE + "pages::hints"
HINT_BODIES = {HINTS, PAGE_HINTS}
PREPARE = "xp_native_viewer_prepare"
LEND = viewer.DEVICE + "rows::image"
SCENE = viewer.DEVICE + "diagnostic::"
PUBLISH = "xp_native_replay_publish"
PAINT, BAND, RELEASE = "xp_viewer_image_paint", "xp_viewer_image_band", "xp_viewer_image_release"
SLOTS = {
    SLOT: ROOT,
    "ViewerImage.PresentationRows.paint": PAINT,
    "ViewerImage.DetachedRows.band": BAND,
    "ViewerImage.DetachedRows.release": RELEASE,
}
Native = namedtuple("Native", "deliver paint band release bytes detach restore capture scene list")


COMPOSED = viewer.DEVICE + "composed::"
FRAME_BODY = f"<{COMPOSED}Frame>::"
VISIT = f"<{COMPOSED}Visit>::"
OWNER = f"<{COMPOSED}Composed>::"
FRAME_SLOTS = {
    "ViewerFrame.PresentationRows.paint": "xp_viewer_paint",
    "ViewerFrame.PresentationRows.popup": "xp_viewer_popup",
    "ViewerFrame.DisplaySource.paint": "xp_viewer_composed_feed",
    "ViewerFrame.DetachedRows.band": "xp_viewer_recorded_band",
    "ViewerFrame.DetachedRows.release": "xp_viewer_release_rows",
}


def native(one, functions=()):
    """The list frame of an error page, and its operations after a capture."""
    if "xp_viewer_paint" in functions:
        return Native(OWNER + "lend", "xp_viewer_paint", "xp_viewer_recorded_band", "xp_viewer_release_rows",
                      "xp_layered_bytes", "xp_native_splash_adopt", VISIT + "restore",
                      viewer.DEVICE + "pages::capture", OWNER + "scene", OWNER + "over")
    deliver = "ListBandPresentation::deliver("
    return Native(
        deliver=one(deliver), paint=one(deliver, "::_FUN(void*, unsigned char*, int, int)"),
        band=one("ListBandPresentation::Frozen::band("),
        release=one("ListBandPresentation::releaseDetachedRows(", "#1}::_FUN(void*)"),
        bytes=one("ListBandPresentation::releaseDetachedRows(", "#3}::_FUN(void*)"),
        detach=one("ListBandPresentation::releaseDetachedRows("), restore="ListBandPresentation::restorePopups()",
        capture=one("viewer::captureHints("),
        scene=one("viewer::(anonymous namespace)::composeScene("),
        list=one("viewer::(anonymous namespace)::compose("))


def check_slots(slots, *, composed=True):
    actual = {slot: name for group in slots.values() for slot, name in group.items()
              if slot.partition(".")[0] in (GROUP, "ViewerImage", "ViewerFrame")}
    expected = SLOTS | FRAME_SLOTS if composed else SLOTS
    require(actual == expected, f"Review viewer page bindings: {actual}")


def mentions(body, address, name):
    """Lines of a function that take this address.
    objdump gives no name when the target starts a 4 KiB page: lui, then mv of the same register.
    """
    found = [line for line in body.splitlines() if f"# {address} <{name}>" in line]
    if address.endswith("000"):
        pair = r"lui\s+(\w+),0x" + address[:-3] + r"\n([^\n]*\smv\s+\1,\1)(?=\n|$)"
        found += [line for _, line in re.findall(pair, body)]
    return found


def evidence(functions, blocks, elf, symbols=None):
    """The writers of the stored root and of its two callbacks, and the row table of an image."""
    found = {}
    for name, users in {ROOT: {SCREEN + "publish", ROOT}, BARE: {ROOT}, REMEMBER: {ROOT}, PAINT: {LEND}}.items():
        address = functions[name]["address"]
        actual = {n: lines for n, body in blocks.items() if (lines := mentions(body, address, name))}
        require(set(actual) == users, f"Review users of {name}: {sorted(actual)}")
        found[name] = actual
    require(f"<{PUBLISH}>" in blocks[SCREEN + "publish"], "Changed viewer publication")
    table = viewer.DEVICE + "rows::IMAGE_ROWS"
    refs = set(re.findall(r"# (\w+) <" + re.escape(table) + ">", blocks[LEND]))
    if not refs and symbols is not None:
        # For a page-aligned table objdump leaves the lui/mv pair unnamed.
        # Bind the third argument of xp_native_splash_adopt to the linked
        # 28-byte read-only object before checking its callbacks below.
        matches = re.findall(r"^([0-9a-f]{5}000) 0000001c r " + re.escape(table) + "$",
                             symbols.read_text(), re.M)
        if len(matches) == 1:
            address, = matches
            load = (r"\blui\s+a2,0x" + address[:-3] + r"\n[^\n]*\bmv\s+a2,a2\n"
                    r"[^\n]*\bmv\s+a0,\w+\n[^\n]*\bmv\s+a1,\w+\n"
                    r"[^\n]*\bauipc\s+ra,0x[0-9a-f]+\n"
                    r"[^\n]*\bjalr\s+-?\d+\(ra\) # \w+ <xp_native_splash_adopt>")
            if len(re.findall(load, blocks[LEND])) == 1:
                refs.add(address)
    require(len(refs) == 1, "Missing viewer image table")
    words = _elf_words(elf, int(*refs, 16), 7)
    expected = [int(functions[n]["address"], 16) for n in (BAND, RELEASE)] + [0] * 4
    require(words and words[:6] == expected and words[6] & 255 == 0, "Changed viewer image table")
    found["IMAGE_ROWS"] = words
    # pages.rs passes the constant Prepare::Capture in either linked body.
    hints = HINT_BODIES.intersection(blocks)
    require(len(hints) == 1, f"Review viewer hint bodies: {sorted(hints)}")
    body = blocks[hints.pop()]
    if "xp_viewer_paint" in functions:
        capture = viewer.DEVICE + "pages::capture"
        plane = viewer.DEVICE + "pages::paint_plane"
        strip = viewer.DEVICE + "pages::hint_strip"
        require(f"<{capture}>" in body and f"<{plane}>" in blocks[capture]
                and f"<{strip}>" in blocks[plane],
                "Changed viewer hint capture")
        return found
    call = re.search(r"\bli\s+a0,0\n(?:[^\n]*\bauipc\b[^\n]*\n)?[^\n]*<" + re.escape(PREPARE) + ">", body)
    require(call and body.count(f"<{PREPARE}>") == 1, "Changed viewer hint capture")
    return found


def rows(names, arm=None):
    """What the labels can hold: the image, the frame of the error page, or either of a captured page."""
    kinds = {IMAGE: ({PAINT}, {BAND}, {RELEASE}), ERROR: ({names.paint}, {names.band}, {names.release})}
    paint, band, release = kinds[arm] if arm else (a | b for a, b in zip(kinds[IMAGE], kinds[ERROR]))
    # Neither table has a second preparation (viewer/device/rows.rs, ListBandPresentation.cpp).
    return dict(page={BARE}, paint=paint, first=set(), band=band, prepare=set(), release=release, releasePixels=set())


def outgoing(n, children, arm, names, visit, bridge):
    """Callees of n behind the stored viewer. visit is the label visitor, or None for a copy.

    bridge is viewer::prepare, the native half of every request (src/activities/util/ViewerBands.cpp).
    """
    if arm == FRAME:
        if n == ROOT:
            return children & {DELIVER, viewer.DEVICE + "tr"}
        if n == DELIVER:
            # bands.rs: the root passes only Base::Confirmation or Base::White here.
            return children - {viewer.LOAD} - HINT_BODIES
        return children
    if n == ROOT:
        return children - {DELIVER, viewer.DEVICE + "tr"}
    if n == BARE:
        error = {c for c in children if c.startswith(SCENE)}
        require(len(error) == 1, f"Changed viewer error page: {error}")
        hints = HINT_BODIES & children
        image = {viewer.LOAD, LEND} | hints
        require(len(hints) == 1 and image <= children, "Changed viewer image page")
        return children - (error if arm == IMAGE else image)
    if n == bridge:
        # Each arm composes one thing. evidence() checks the request of the hints.
        return {names.capture} if arm == IMAGE else children - {names.capture, names.list}
    if n == LEND and visit:
        return children - {"xp_native_splash_adopt"} | {visit}
    if n in (names.deliver, names.paint):
        # bands.rs lends the error page without layers. That frame has no original, so neither its copy
        # nor its rows ask for saved popups (ViewerBands.cpp: lend, ListBandPresentation.cpp: deliver).
        children = children - {names.restore}
    if n == names.deliver and visit:
        return children - {names.detach} | {visit}
    return children


def arms(chain):
    """The bases that a caller can still find in the record.

    Screen::paint clears an image before its first popup, so no popup inside
    that call decodes the old image again.
    """
    return tuple(arm for arm in ARMS if arm != IMAGE or SCREEN + "paint" not in chain)
