"""The Rust popup layer and its contract with the lists, on the X3.

app/scene/overlay.rs draws every popup. It has two ways, and both end the deep
route of the screen below before a label is recorded:

T, over the shown screen. show() makes a layer. capture() asks the screen below
for detached rows. A native list leaves its saved popups out of that route, and
the Finish step adds them after the route has returned. The label is recorded
after that.

N, above a live source. ask() sends a visitor into the replay. A native list
gives its checked frame away (Take), its route returns, and the Popup step draws
on the frame. Every other source keeps its frame and gets the request while its
rows are live. visit() lends rows to a redraw in the same two ways (Lend).

One native function does the four steps. Its first argument is a constant at
each call, so this module binds each caller with its own step.
"""

from pathlib import Path
import re

from linked import require

ROOT = Path(__file__).resolve().parents[2]
OVER = "xp_ffi::app::scene::overlay::"
SNAPSHOT = f"<{OVER}Snapshot>::"
DRAWN = "xp_ffi::app::popup::over_bands"  # Every label and bar of a Rust caller.
SUBMIT = "xp_popup_submit"
SHOW, CAPTURE, ABOVE, ASK, VISIT = (OVER + n for n in ("show", "capture", "above", "ask", "visit"))
BEGIN, LOG = OVER + "begin", "xp_ffi::app::scene::list::log_failure"
SEND, PREPARE, RECORD, LABELS, PAINT = (SNAPSHOT + n for n in ("send", "prepare", "record", "labels", "paint"))
RESET = f"<{OVER}Parent>::reset"
RESET_LINE = "scene/overlay.rs:101"
POPUP_VISIT, LOAN_VISIT = "xp_popup_visit", "xp_popup_loan_visit"
ROWS, DESTROY = "xp_popup_layer_rows", "xp_popup_layer_destroy"
LEND_PAINT, FEED = "xp_popup_layer_paint", "xp_popup_layer_feed"
OPERATIONS = {"band": "xp_popup_layer_band", "release": "xp_popup_layer_release",
              "prepare": "xp_popup_layer_prepare", "releasePixels": "xp_popup_layer_release_pixels",
              "redrawScratch": "xp_popup_layer_scratch", "planBytes": "xp_popup_layer_bytes"}
OWNER = "PopupLayer"
SLOTS = {"OwnedPresentation.rows": ROWS, "OwnedPresentation.destroy": DESTROY, "PresentationRows.paint": LEND_PAINT,
         "DisplaySource.paint": FEED, **{"DetachedRows." + kind: name for kind, name in OPERATIONS.items()}}

LIST = "ListBandPresentation::"
FRAME = "xp_native_list_frame"
TAKE, SEND_FRAME, LEND, FINISH = (LIST + n for n in (
    "take(PresentationRows&)", "sendPopup(ListBandPresentation*, PopupRequest const&)",
    "lend(ListBandPresentation*, void (*)(void*, PresentationRows&), void*)", "finish(DetachedRows&)"))
# XpListFrame in PresentationSource.h, in this order.
STEPS = (TAKE, SEND_FRAME, LEND, FINISH)
CALLS = {POPUP_VISIT: TAKE, LOAN_VISIT: TAKE, ABOVE: SEND_FRAME, VISIT: LEND, CAPTURE: FINISH}
SUBMIT_FRAME = LIST + "submitPopup(PopupRequest const&)"
RESTORE = LIST + "restorePopups()"
RECORD_LIST = "xp_popup_record"
RECORD_POPUP = "xp_ffi::app::scene::list::record::layer"
ABOVE_LIST = OVER + "above_list"
# Every option dialog, live or copied, above a list or a reader screen: its record and
# the painter below it. The painter and the wrapped lines of its texts keep their frames.
DIALOG = "xp_ffi::app::epub::option_popup::layer::record"
DIALOG_PAINT = "xp_ffi::app::epub::option_popup::saved::paint"
DIALOG_LINES = "xp_ffi::app::epub::option_popup::saved::lines"
DIALOG_SOURCE = "<xp_ffi::app::epub::option_popup::Source>::"
FAST = "xp_ffi::app::popup::fast"
# What record::layer calls back for a layer, and for one popup above a native list.
LAYER_ITEMS, LIST_ITEM = LABELS + "::{closure#2}", OVER + "xp_popup_record::{closure#1}"

# (function, replay.py kind, mode) of each stored call in overlay.rs.
SITES = {
    ASK: ("PresentationSource.replay", "visit"),
    VISIT: ("PresentationSource.replay", "visit"),
    CAPTURE: ("PresentationSource.replay", "capture"),
    PREPARE: ("prepare", "detached"),
    LABELS: ("redrawScratch", "detached"),
    PAINT: ("band", "detached"),
    RESET: ("release", "detached"),
    OPERATIONS["releasePixels"]: ("releasePixels", "detached"),
}
BYTES = (RECORD + "::{closure#", OVER + OPERATIONS["planBytes"] + "::{closure#")

# Every live visit of these lists replays a receipt that publishes its popup and
# has no lent raster below it, so Take always succeeds. check_takes() proves it.
TAKES = {"Message", "TextSettings", "Crash", "RecordedList", "Menu", "Update", "Wifi", "Transfer", "Home", "ReaderList",
         "XtcChapters"}
UNPUBLISHED = {  # Frames that keep their popup: a copy, or the viewer.
    "src/activities/util/ViewerBands.cpp": 1,
    "src/components/SimpleScreenPresentation.cpp": 1,
    "src/components/SleepListSource.cpp": 1,
}
RASTERS = {  # Each native owner of a lent raster.
    "src/activities/reader/RustEpubResources.cpp": 1,
    "src/activities/util/ViewerBands.cpp": 1,
    "src/components/ListBandPresentation.cpp": 1,
    "src/components/SimpleScreenPresentation.cpp": 1,
    "src/components/SleepListSource.cpp": 1,
}


def classify(function):
    if function in SITES:
        return SITES[function]
    return ("planBytes", "detached") if function.startswith(BYTES) else None


# Popups on the way to sleep, by a function that every such route passes.
LANES = {
    "loading popup before the sleep sync": "SleepNetwork::join(bool)",
    "plugin toast before sleep": "xp_ffi::plugin::drain::before_sleep",
    "sleep picture above a popup": "xp_native_sleep_capture",
}


def lanes(rows):
    """The deepest route of each lane, for each task."""
    best = {}
    for row in rows:
        for lane, name in LANES.items():
            if name in row["prefix"] and layered(row["prefix"]):
                key = f"{row['task']}/{lane}"
                best[key] = max(best.get(key, 0), row["total"])
    require({key.partition("/")[2] for key in best} == set(LANES), f"Missing popup before sleep: {sorted(best)}")
    return best


def split_slots(slots):
    """Remove the operations of the layer. A layer never sits below another one, so
    only the callers of an owned screen reach them (replay.py: overlay, popup_ops)."""
    found = {}
    for kind, group in slots.items():
        for slot in [s for s in group if s.partition(".")[0] == OWNER]:
            found[slot.partition(".")[2]] = group.pop(slot)
    require(found == SLOTS, f"Review the popup layer bindings: {found}")
    return found


def requests(blocks, entry):
    """Each caller of a native entry with the constant first argument of every call."""
    found = set()
    for caller, body in blocks.items():
        lines = body.splitlines()
        for i, line in enumerate(lines):
            if caller == entry or f"<{entry}>" not in line:
                continue
            values = re.findall(r"\s(?:li\s+a0,(\d+)|\w+\s+a0,.*)$", "\n".join(lines[max(0, i - 8):i]), re.M)
            require(values and values[-1], f"Unknown request to {entry} in {caller}")
            found.add((caller, int(values[-1])))
    return found


def check_takes(root=ROOT):
    """The three conditions of a take, and every frame that does not meet them."""
    code = {str(p.relative_to(root)): " ".join(p.read_text().split())
            for folder in ("src", "lib") for p in sorted((root / folder).rglob("*.cpp"))}
    header = " ".join((root / "src/components/ListBandPresentation.h").read_text().split())
    require("bool outlivesRoute() const { return original && publishPopup && !raster; }" in header
            and "bool publish = true" in header and header.count("publishPopup = ") == 2,
            "Review the conditions of a taken list frame")
    count = lambda pattern: {p: n for p, text in code.items() if (n := len(re.findall(pattern, text)))}
    require(count(r"(?:->|\.)replay\((?:[^;()]|\([^;()]*\))*, (?:false|!underlay)\);") == UNPUBLISHED,
            "Review the list frames that keep their popup")
    require(count(r"(?:->|\.)(?:prepareRaster|useDetachedUnderlay)\(") | {"src/components/ListBandPresentation.cpp": 1}
            == RASTERS, "Review the list frames with a lent raster")
    source = code["src/components/ListBandPresentation.cpp"]
    require("if (rows.popup != popup) return false;" in source
            and "return frame.taken = frame.outlivesRoute();" in source
            and "if (serial && serial->deferPopups && frame->outlivesRoute()) { "
                "serial->adopt(frame.release(), WITHOUT_POPUPS); return true; }" in source,
            "Review how a list gives its frame away")
    overlay = " ".join((root / "rust/crates/xp-ffi/src/app/scene/overlay.rs").read_text().split())
    require("defer: !repeat && !sleep," in overlay and "capture(&layer, false, false, false, true," in overlay,
            "Review which captures leave the saved popups out")


def bind_steps(functions, direct, blocks):
    """Give each caller its own step, instead of all four."""
    require(direct[FRAME] == set(STEPS) and functions[FRAME]["frame"] == 0, f"Review the list frame entry: {direct[FRAME]}")
    found = requests(blocks, FRAME)
    require(found == {(caller, STEPS.index(step)) for caller, step in CALLS.items()}, f"Review the list frame steps: {found}")
    for caller, step in CALLS.items():
        direct[caller] = direct[caller] - {FRAME} | {step}
    return sorted(found)


def theme(start, blocks):
    """The theme refresh that the first call of a dialog links. The compiler can clone it."""
    name = "refreshSharedUiThemeTokens(short)"
    found = {n for n in (name, name + " [clone .isra.0]") if f"<{n}>" in blocks[start]}
    require(len(found) == 1, f"Review the theme of the option dialog: {sorted(found)}")
    return found.pop()


def asker(chain):
    """The chain up to the function that asked for a popup above a live source."""
    if chain[-1] == ASK:
        chain = chain[:-1]
    return chain[:-1] if chain[-1] == ABOVE else chain


def question(row):
    """The prefix of a row. A popup on a taken frame counts as part of the question that got the frame."""
    path = row["prefix"]
    return [*path, ASK] if row.get("step") and path[-1] == ABOVE else path


def keeper(chain):
    """The function that holds a taken frame. ask() has returned the frame to above()."""
    return chain[:-1] if chain[-1] == ASK else chain


def captured_by(chain):
    """The caller of the capture that ends this chain, or None."""
    return chain[-2] if len(chain) > 1 and chain[-1] == CAPTURE else None


def layered(chain):
    """Whether a function of the layer is in this chain."""
    return any(OVER in n or n in (ROWS, SUBMIT) for n in chain)


def transient(chain):
    """A new popup reads the shown screen once. Only sleep asks for repeatable rows."""
    return SHOW in chain
