"""The Rust popup layer and its contract with the lists, on the X3.

app/scene/overlay.rs draws every popup. It has two ways:

Over the shown screen, show() makes a layer. capture() asks the screen below for
detached rows, and the label is recorded after that route has returned.

Above a live source, above() sends a visitor into the replay. The source keeps its
frame and gets the request while its rows are live.
"""

from pathlib import Path
import re

from linked import require

ROOT = Path(__file__).resolve().parents[2]
OVER = "xp_ffi::app::scene::overlay::"
SNAPSHOT = f"<{OVER}Snapshot>::"
DRAWN = "xp_ffi::app::popup::over_bands"  # Every label and bar of a Rust caller.
SUBMIT = "xp_popup_submit"
SHOW, CAPTURE, ABOVE = (OVER + n for n in ("show", "capture", "above"))
REDRAW = "xp_screen_redraw"  # app/scene/shown.rs sends a shown screen again.
BEGIN, LOG = OVER + "begin", "xp_ffi::app::scene::list::log_failure"
SEND, PREPARE, RECORD, LABELS, PAINT = (SNAPSHOT + n for n in ("send", "prepare", "record", "labels", "paint"))
RESET = f"<{OVER}Parent>::reset"
RESET_LINE = "scene/overlay.rs:83"
POPUP_VISIT = "xp_popup_visit"
ROWS, DESTROY = "xp_popup_layer_rows", "xp_popup_layer_destroy"
LEND_PAINT, FEED = "xp_popup_layer_paint", "xp_popup_layer_feed"
OPERATIONS = {"band": "xp_popup_layer_band", "release": "xp_popup_layer_release",
              "prepare": "xp_popup_layer_prepare", "releasePixels": "xp_popup_layer_release_pixels",
              "redrawScratch": "xp_popup_layer_scratch", "planBytes": "xp_popup_layer_bytes"}
OWNER = "PopupLayer"
SLOTS = {"OwnedPresentation.rows": ROWS, "OwnedPresentation.destroy": DESTROY, "PresentationRows.paint": LEND_PAINT,
         "DisplaySource.paint": FEED, **{"DetachedRows." + kind: name for kind, name in OPERATIONS.items()}}

SUBMIT_FRAME = "ListBandPresentation::submitPopup(PopupRequest const&)"
RECORD_LIST = "xp_popup_record"
RECORD_POPUP = "xp_ffi::app::scene::list::record::layer"
# Every option dialog, live or copied, above a list or a reader screen: its record and
# the painter below it. The painter and the wrapped lines of its texts keep their frames.
DIALOG = "xp_ffi::app::epub::option_popup::layer::record"
DIALOG_PAINT = "xp_ffi::app::epub::option_popup::saved::paint"
DIALOG_LINES = "xp_ffi::app::epub::option_popup::saved::lines"
DIALOG_SOURCE = "<xp_ffi::app::epub::option_popup::Source>::"
FAST = "xp_ffi::app::popup::fast"
# What record::layer calls back for a layer, and for one label above a picture of the viewer.
LAYER_ITEMS, LIST_ITEM = LABELS + "::{closure#2}", OVER + "xp_popup_record::{closure#1}"

# (function, replay.py kind, mode) of each stored call in overlay.rs.
SITES = {
    ABOVE: ("PresentationSource.replay", "visit"),
    REDRAW: ("PresentationSource.replay", "visit"),
    CAPTURE: ("PresentationSource.replay", "capture"),
    PREPARE: ("prepare", "detached"),
    LABELS: ("redrawScratch", "detached"),
    PAINT: ("band", "detached"),
    RESET: ("release", "detached"),
    OPERATIONS["releasePixels"]: ("releasePixels", "detached"),
}
BYTES = (RECORD + "::{closure#", OVER + OPERATIONS["planBytes"] + "::{closure#")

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


def theme(start, blocks):
    """The theme refresh that the first call of a dialog links. The compiler can clone it."""
    name = "refreshSharedUiThemeTokens(short)"
    found = {n for n in (name, name + " [clone .isra.0]") if f"<{n}>" in blocks[start]}
    require(len(found) == 1, f"Review the theme of the option dialog: {sorted(found)}")
    return found.pop()


def asker(chain):
    """The chain up to the function that asked for a popup above a live source."""
    return chain[:-1] if chain[-1] == ABOVE else chain


def captured_by(chain):
    """The caller of the capture that ends this chain, or None."""
    return chain[-2] if len(chain) > 1 and chain[-1] == CAPTURE else None


def layered(chain):
    """Whether a function of the layer is in this chain."""
    return any(OVER in n or n in (ROWS, SUBMIT) for n in chain)


def transient(chain):
    """A new popup reads the shown screen once. Only sleep asks for repeatable rows."""
    return SHOW in chain
