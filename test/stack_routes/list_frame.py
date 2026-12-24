"""The Rust list frame (app/scene/list/layered.rs) below a stored replay, on the X3.

A screen that moves to this frame adds one line to SCREENS. Its replay records the list
with the two functions of that line and lends the rows from the same frame. This module
binds every stored call of the frame, so a screen needs no edge of its own, except for
a painter that it installs itself.

The frame keeps its popups while its route is live. It is never taken by the popup
layer (popup_layer.py: TAKES), so a popup above it is charged on top of the replay.
"""

from pathlib import Path
import re

from graph_inventory import reachable
from linked import _elf_words, require
import popup_layer as popups
import toolbar_replay as toolbar

ROOT = Path(__file__).resolve().parents[2]
APP = "xp_ffi::app::"

# Policy group of a screen: the functions in Recorder.resource and Recorder.valid.
SCREENS = {}

FRAME = APP + "scene::list::layered::"
SOURCE = "rust/crates/xp-ffi/src/app/scene/list/layered.rs"
REPLAY, REPRODUCE, PREPARE, SHOW = (FRAME + n for n in ("replay", "reproduce", "prepare", "show"))
ENTRIES = (REPLAY, REPRODUCE)
INSTALL = (PREPARE, SHOW)
GIVE = f"<{FRAME}Again>::give"
UPDATE = f"<{APP}scene::list::layers::Frame<{FRAME}Device>>::"
RESTORE = UPDATE + "restore"
SUBMIT = UPDATE + f"submit::<<{FRAME}Visitor>::popup::{{closure#0}}>"
RECORD = f"<{FRAME}Device as {APP}scene::list::layers::Ports>::record"
ITEM, FACTS = RECORD + "::{closure#0}", FRAME + "facts"
SCENE = "xp_ui_plan_scene"
# From the function that shows a list to the resource function of its screen, and on to its header.
RECORDING = (PREPARE, f"<{FRAME}Storage>::new", APP + "scene::list::record::list", SCENE)
HEADER = (APP + "scene::list::leaves::header", "xp_native_list_header")
PAINT, POPUP, FEED = "xp_layered_paint", "xp_layered_popup", "xp_layered_feed"
TABLE = FRAME + "PREPARED"
OPERATIONS = {"band": "xp_layered_band", "release": "xp_layered_release",
              "redrawScratch": "xp_layered_scratch", "planBytes": "xp_layered_bytes"}
OWNER = "ListFrame"


def linked(frames):
    """Whether this image has a screen on the Rust frame."""
    return any(n in frames for n in ENTRIES)


def installers(direct):
    """Each function that lends a list to the panel and asks for its refresh."""
    return {n for n, children in direct.items() if PREPARE in children} | {SHOW} & set(direct)


def deepest(start, end, outgoing, frame):
    """The direct path with the most stack, or None."""
    best = {}

    def visit(n, active):
        if n == end:
            return (frame[n], (n,))
        if n not in best:
            found = [visit(child, active | {n}) for child in outgoing(n) if child not in active and child in frame]
            found = [pair for pair in found if pair]
            peak = max(found, default=None)
            best[n] = peak and (peak[0] + frame[n], (n, *peak[1]))
        return best[n]
    pair = visit(start, frozenset())
    return list(pair[1]) if pair else None


def headers(im, render):
    """The path to the header of each screen, from its Session::render down to HEADER[-1]."""
    found = {}
    if not linked(im.frame):
        return found
    sessions = [n for n in im.blocks if n.endswith(" as xp_ffi::app::Session>::render")]
    for group, (resource, _) in SCREENS.items():
        owners = [n for n in im.blocks if f" <{resource}>" in im.blocks[n] and set(im.outgoing(n)) & set(INSTALL)]
        require(owners, f"Missing the recorder of {group}")
        leaf = deepest(resource, HEADER[-1], im.outgoing, im.frame)
        for owner in owners:
            starts = [path for n in sessions if (path := deepest(n, owner, im.outgoing, im.frame))]
            require(starts, f"No screen shows {owner}")
            install, = set(im.outgoing(owner)) & set(INSTALL)
            for a, b in zip((owner, install, *RECORDING[1:]), (install, *RECORDING[1:])):
                im.edge(a, b)
            im.indirect(SCENE, resource, r"\w+", im.initializer(owner, resource))
            for path in starts if leaf else ():
                im.indirect(render[-1], path[0], r"\w+", [f"Session::render of {group}"])
                found[f"{group}/{path[0]}/{owner}"] = [*render, *path, install, *RECORDING[1:], *leaf]
    return found


def register(slots_by_kind, frames, direct):
    """Add the calls of the frame to the policy slots. Return the installers of its screens."""
    for slot, name in slots(frames).items():
        kind = slot.partition(".")[2].removeprefix("DetachedRows.")
        require(slot not in slots_by_kind[kind], f"Duplicate slot {slot}")
        slots_by_kind[kind][slot] = name
    roots = {slot.partition(".")[0]: name for slot, name in slots_by_kind["PresentationSource.replay"].items()}
    check_users(direct, roots)
    check_sources()
    return installers(direct)


def foreign_feed(slot, chain, shows):
    """The panel reads the frame only below a function that shows it, which ends the loan itself.
    Such a refresh can first write the baseline of an older toolbar from its own feed."""
    installed = any(n in shows for n in chain) and not any(n.startswith(toolbar.FINISH) for n in chain)
    return installed != slot.startswith(OWNER + ".")


def bind(edge, callback, popup_facts, native_refresh):
    """The stored calls of the frame. `edge` belongs to one screen, `callback` to every route."""
    for group, (resource, valid) in SCREENS.items():
        edge(group, SCENE, resource, "ui_plan.rs:")
        edge(group, SCENE, valid, "ui_plan.rs:")
    callback(FACTS, popup_facts, "")
    for refresh in (popups.FAST, native_refresh):
        callback(SUBMIT, refresh, "scene/list/layered.rs:658")


def outgoing(n, children, edges, visitor):
    """The calls of one function on the route of a screen. None leaves it to the general rules."""
    if n == SCENE:
        return set(edges[n])
    if n == REPLAY:
        # A visitor reads the rows of the live frame. A copy never calls one.
        return children - {GIVE} | {visitor} if visitor else children - {PAINT, POPUP}
    if n == popups.POPUP_VISIT:
        # The frame refuses to be taken, and gets the request while its rows are live.
        return {c for c in children if not c.startswith("ListBandPresentation::popup(")} | {POPUP}
    return None


def slots(frames):
    """The stored calls of the frame, in the form of the policy slots in replay.py."""
    if not linked(frames):
        return {}
    # PAINT and POPUP have no slot: the route of each screen follows them (outgoing, replay.py).
    names = {f"{OWNER}.DisplaySource.paint": FEED,
             **{f"{OWNER}.DetachedRows.{kind}": name for kind, name in OPERATIONS.items()}}
    missing = sorted({PAINT, POPUP, *names.values()} - set(frames))
    require(not missing, f"Unlinked function of the Rust list frame: {missing}")
    return names


def check_table(functions, blocks, elf):
    """The table of the detached rows holds exactly the functions of slots()."""
    refs = {address for body in blocks.values() for address in re.findall(rf"# (\w+) <{re.escape(TABLE)}>", body)}
    require(len(refs) == 1, f"Missing operations of the Rust list frame: {sorted(refs)}")
    address, = refs
    words = _elf_words(elf, int(address, 16), 7)
    at = lambda kind: int(functions[OPERATIONS[kind]]["address"], 16)
    require(words and words[:6] == [at("band"), at("release"), 0, 0, at("redrawScratch"), at("planBytes")]
            and words[6] & 255 == 1, "Changed operations of the Rust list frame")
    return dict(address=address, words=words)


def check_users(direct, roots):
    """A screen without a line, or a line without a screen, stops the audit."""
    below = {group: set(reachable(direct, [root])) | {root} for group, root in roots.items()}
    found = {group for group, names in below.items() if names & set(ENTRIES)}
    require(found == set(SCREENS), f"Review the screens of the Rust list frame: no line {sorted(found - set(SCREENS))}, "
            f"no screen {sorted(set(SCREENS) - found)}")
    callers = {n for n, children in direct.items() if children & set(ENTRIES)} - set(ENTRIES)
    unknown = callers.difference(*(below[group] for group in found))
    require(not unknown, f"Another caller of the Rust list frame: {sorted(unknown)}")


def module(path):
    """The Rust path of a source file of xp-ffi."""
    name = str(path).split("xp-ffi/src/", 1)[1].removesuffix(".rs").removesuffix("/mod").replace("/", "::")
    return "xp_ffi::" + name + "::"


def check_sources(root=ROOT):
    """Every file that replays through the frame holds the functions of a line in SCREENS."""
    folder = root / "rust/crates/xp-ffi/src"
    named = [n for line in SCREENS.values() for n in line]
    used = set()
    for path in sorted(folder.rglob("*.rs")):
        if "app/scene/list/" in str(path):
            continue  # The frame itself, with its sleep copy.
        text = path.read_text()
        if re.search(r"\blayered::(?:\{[^}]*\b)?(?:replay|reproduce)\b", text):
            place = module(path)
            hits = {n for n in named if n.startswith(place)}
            require(hits, f"Add the screen to list_frame.SCREENS: {path.relative_to(root)}")
            used |= hits
    return used
