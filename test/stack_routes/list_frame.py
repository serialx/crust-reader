"""The Rust list frame (app/scene/list/layered.rs) below a stored replay, on the X3.

A screen that moves to this frame adds one line to SCREENS. Its replay records the list
with the two functions of that line and lends the rows from the same frame. This module
binds every stored call of the frame, so a screen needs no edge of its own, except for
a painter that it installs itself.

A copy for sleep (app/scene/list/sleep_copy.rs) records the picture again in a function
of the screen. Such a pair of functions is one line of COPIES. The copy is measured with
its own recorder, below the screen that captures it and below each reader of its rows.

The frame keeps its popups while its route is live, so a popup above it is charged on
top of the replay.
"""

from functools import cache
from pathlib import Path
import re

from graph_inventory import reachable
import kept_routes
from linked import _elf_words, require
import popup_layer as popups
from replay_owners import SHELLS
import toolbar_replay as toolbar
import viewer_page

ROOT = Path(__file__).resolve().parents[2]
APP = "xp_ffi::app::"

# A screen on scene/shown_list.rs has its own copy of the resource function.
LEAF = APP + "scene::shown_list::leaf::<" + APP + "scene::shown_list::Listed<{}>>"
KNOWN = APP + "scene::shown_list::known"
KO = APP + "koreader_view::paint::bands::"
SHELL = APP + "catalog::shell::paint::"
DETAILS = APP + "catalog::details::page::replay::"

# Policy group of a screen: the functions in Recorder.resource and Recorder.valid.
BY_HANDLE = APP + "scene::shown_list::leaf::<" + APP + "scene::shown_list::ByHandle>"
KEYS = APP + "keyboard::replay::xp_keyboard_"
SCREENS = {
    "Transfer": (LEAF.format(APP + "transfer::paint::bands::Operands"), KNOWN),
    **{group: (LEAF.format(KO + "Leaves"), KNOWN) for group in ("KoSettings", "ManualSync", "Catalog")},
    **{group: (LEAF.format(SHELL + f"Leaves<{ty}>"), KNOWN) for group, ty in SHELLS.items()},
    "Update": (LEAF.format(APP + "updates::paint::replay::Leaves"), KNOWN),
    "Details": (LEAF.format(DETAILS + "Leaves"), KNOWN),
    "RecordedList": ("xp_recorded_list_leaf", "xp_recorded_list_valid"),
    "Menu": ("xp_menu_leaf", "xp_menu_valid"),
    "Wifi": ("xp_wifi_leaf", "xp_wifi_valid"),
    "TextSettings": ("xp_text_settings_leaf", "xp_text_settings_valid"),
    **{group: (BY_HANDLE, KNOWN) for group in ("Message", "Crash", "Qr", "Dialog")},
    "Keyboard": (KEYS + "leaf", KEYS + "valid"),
    "Home": (APP + "home::bands::leaf", APP + "home::bands::known"),
    "ReaderList": (APP + "epub::children::displayed::resource", APP + "epub::children::displayed::valid"),
    "XtcChapters": (APP + "epub::xtc::chapters::replay::resource", APP + "epub::xtc::chapters::replay::valid"),
}
# The functions in Custom.draw of a screen, and of the copies that keep them. Another screen has
# only the common leaves.
CUSTOM = {
    "Transfer": [APP + "transfer::paint::bands::line", APP + "transfer::paint::bands::bar", SHELL + "qr_draw"],
    **{group: [KO + "centered", KO + "failed"] for group in ("KoSettings", "ManualSync", "Catalog")},
    **{group: [SHELL + "qr_draw"] for group in SHELLS},
    **{group: [DETAILS + name for name in ("cover", "placeholder", "page")] for group in ("Details", "DetailsCopy")},
    "RecordedList": ["xp_recorded_list_preview"],
    "Wifi": ["xp_wifi_leaf_text"],
    "Dialog": ["xp_utility_footer_leaf", "xp_keypad_footer_leaf"],
    "Qr": ["xp_utility_footer_leaf", "xp_qr_leaf"],
    "SlotCopy": ["xp_utility_footer_leaf", "xp_keypad_footer_leaf", "xp_qr_leaf"],
    "ReaderList": ["xp_keypad_footer_leaf", "xp_library_mark_leaf"],
    "ListCopy": ["xp_keypad_footer_leaf", "xp_library_mark_leaf", "xp_library_header_leaf", "xp_recorded_list_preview",
                 APP + "epub::children::text::view::replay::sleep::preview",
                 "xp_wifi_leaf_text", APP + "transfer::paint::bands::line", APP + "transfer::paint::bands::bar",
                 SHELL + "qr_draw", KO + "centered", KO + "failed"],
}
# Each function of scene/shown_list.rs that asks a screen of a Slot for the leaf of a handle.
ASKS = (BY_HANDLE, APP + "scene::shown_list::commands")

# A message is shown when its activity starts, on the loop task, and has no header (app/startup/replay.rs).
ENTERED = {APP + "startup::replay::message"}

# A function that prepares a list, or one of its callers, and the functions that then ask for the
# refresh. Only for a list that `refreshers` cannot follow: here the recorder returns its loan
# (scene/shown_list.rs: Loan).
RETURNED = {
    APP + "startup::replay::dialog::show": ("<xp_ffi::app::dialog::Target>::render",
                                            "<xp_ffi::app::epub::children::owned::Percent>::paint"),
    APP + "epub::children::qr::replay::show": ("<xp_ffi::app::epub::children::owned::Qr>::publish",),
}

# The screens that never have options above their list. check_plain() proves it for each submitter.
PLAIN = {"Home"}

FRAME = APP + "scene::list::layered::"
SOURCE = "rust/crates/xp-ffi/src/app/scene/list/layered.rs"
REPLAY, REPRODUCE, PREPARE, SHOW = (FRAME + n for n in ("replay", "reproduce", "prepare", "show"))
ENTRIES = (REPLAY, REPRODUCE)
INSTALL = (PREPARE, SHOW)
GIVE, LEND = f"<{FRAME}Again>::give", f"<{FRAME}Again>::lend"
UPDATE = f"<{APP}scene::list::layers::Frame<{FRAME}Device>>::"
RESTORE = UPDATE + "restore"
SUBMIT = UPDATE + f"submit::<<{FRAME}Visitor>::popup::{{closure#0}}>"
RECORD = f"<{FRAME}Device as {APP}scene::list::layers::Ports>::record"
ITEM, FACTS = RECORD + "::{closure#0}", FRAME + "facts"
SCENE = "xp_ui_plan_scene"
# From the function that shows a list to the resource function of its screen, and on to its header.
RECORDING = (PREPARE, f"<{FRAME}Storage>::new", APP + "scene::list::record::list", SCENE)
DRAW = APP + "scene::list::leaves::draw"
HEADER = (APP + "scene::list::leaves::header", APP + "scene::list::leaves::xp_native_header_measure")
HEADER_ACTIONS = APP + "scene::list::leaves::xp_native_header_actions"
PAINT, POPUP, FEED = "xp_layered_paint", "xp_layered_popup", "xp_layered_feed"
TABLE = FRAME + "PREPARED"
OPERATIONS = {"band": "xp_layered_band", "release": "xp_layered_release",
              "redrawScratch": "xp_layered_scratch", "planBytes": "xp_layered_bytes"}
OWNER = "ListFrame"

# Sleep copy: record and destroy of its sleep_copy::Screen, then Recorder.resource and Recorder.valid.
KIT = "ListCopy"
COPIES = {KIT: ("xp_list_copy_described", "xp_list_copy_undescribed", "xp_list_copy_leaf", "xp_list_copy_valid"),
          "SlotCopy": ("xp_slot_copy_record", "xp_slot_copy_destroy", "xp_list_copy_leaf", "xp_list_copy_valid"),
          "KeyboardCopy": ("xp_keyboard_copy_record", "xp_keyboard_copy_destroy", *SCREENS["Keyboard"]),
          "DetailsCopy": ("xp_details_record", "xp_details_destroy", *SCREENS["Details"])}
# The screens and copies with rows of a parent screen below them (Style::below, Copy::below).
# The parent is a list or an EPUB page. It has no rows below itself.
BELOW = {"Dialog", "SlotCopy"}
# The copies that are never below another list. No dialog opens over the keyboard.
TOP = {"KeyboardCopy"}

SLEEP = APP + "scene::list::sleep_copy::"
SLEEP_SOURCE = "rust/crates/xp-ffi/src/app/scene/list/sleep_copy.rs"
CAPTURE, ADOPT, AGAIN = SLEEP + "store::<", SLEEP + "adopt", f"<{SLEEP}Commands>::reproduce"
COPY = {"band": "xp_list_copy_band", "release": "xp_list_copy_release", "prepare": "xp_list_copy_prepare",
        "releasePixels": "xp_list_copy_drop_pixels", "redrawScratch": "xp_list_copy_scratch",
        "planBytes": "xp_list_copy_bytes"}
# The battery and clock that a header reads only without a sample, and where each leaf passes one.
STATUS = ("HalGPIO::isUsbConnected(", "HalPowerManager::getBatteryPercentage(", "HalClock::")
SAMPLED = {"src/components/ListLeaves.cpp": "sample.percentage = powerManager.getBatteryPercentage();",
           "rust/crates/xp-ffi/src/app/scene/list/leaves.rs": "*reading = status(sample);",
           "src/components/themes/BaseTheme.cpp": "sample ? sample->charging : gpio.isUsbConnected()"}
# These record a list and return its loan. Their callers refresh the panel and end the loan.
LENDERS = (APP + "epub::children::displayed::prepare", f"<{APP}epub::children::end::EndRows>::paint",
           f"<{APP}epub::children::owned::ListFrame>::paint",
           f"<{APP}epub::children::bookmark_owned::Bookmarks>::paint::<",
           f"<{APP}library_list::session::paint::Target>::prepare")
# The text of each stored call in the two sources, and what it calls.
STORED = {
    SLEEP_SOURCE: {
        "(self.screen.record)(": "record", ".screen.destroy)(raw)": "destroy", "turn(": "turn",
        "= leaf(command)?": "leaf", "!prepare(owner)": "prepare", "(operations.release)(self.owner)": "release",
        "release(owner);": "releasePixels", "XP_APP_TEXT_FACTS.flash)(": None, "= match leaf {": None},
    SOURCE: {
        "(operations.band)(": "band", "bytes(owner)": "planBytes", "popup_facts)(": None, "visit(context,": None,
        "(request.refresh)(native)": None, "XP_APP_TEXT_FACTS.flash)(": None, "match self {": None},
}
ROWS = ("band", "release", "prepare", "releasePixels", "planBytes")


def linked(frames):
    """Whether this image has a screen on the Rust frame."""
    return any(n in frames for n in ENTRIES)


def installers(direct):
    """Each function that lends a list to the panel and asks for its refresh."""
    lent = {n for n in direct if n.startswith(LENDERS)}
    return {n for n, children in direct.items() if children & {PREPARE, *lent}} - lent | {SHOW} & set(direct)


def refreshers(installers, direct, traces):
    """Each function that asks for the refresh while the list of an installer is on the panel.

    A screen can prepare its list in one function and refresh in a caller, or in a function that
    the same caller calls next. The call of show() has no line, so show() counts as one.
    The search is a guess from the call graph. It stops with an error when it leaves the screen,
    or when it finds two functions. Then RETURNED must name them.
    """
    @cache
    def lines(path):
        return (ROOT / "rust/crates/xp-ffi/src" / path).read_text().splitlines()

    def asks(n):
        places = [loc[0].split("xp-ffi/src/")[-1].rpartition(":") for _, _, loc in traces.get(n, ()) if loc]
        return any(path.startswith("app/") and line.isdigit() and re.search(r"\b(resources|services)\.refresh\)\(", lines(path)[int(line) - 1])
                   for path, _, line in places)
    callers = {n: {a for a, children in direct.items() if n in children} for n in direct}
    found, seen, waiting = set(), set(), sorted((n, n) for n in installers)
    while waiting:
        n, installer = waiting.pop()
        if (n, installer) in seen:
            continue
        seen.add((n, installer))
        if n in RETURNED:
            # A new caller needs its line. It can refresh through the named function.
            named = set(RETURNED[n])
            above = {c for c in callers[n] if not ({c} | direct[c]) & named}
            require(not above and named <= set(direct), f"Review who refreshes the list of {n}: {sorted(above | named - set(direct))}")
            found |= named
            continue
        require(not shared(n, direct), f"The refresh of the list of {installer} is not in its screen: "
                f"{n} calls other screens too. Name it in list_frame.RETURNED")
        here = {n} & {SHOW} or {a for a in {n} | direct[n] if asks(a)}
        require(len(here) < 2, f"Two functions can refresh the list of {installer} below {n}: {sorted(here)}. "
                "Name them in list_frame.RETURNED")
        found |= here
        if not here:
            require(callers[n], f"No refresh of the list above {n}")
            waiting += ((caller, installer) for caller in callers[n])
    return found


def shared(n, direct):
    """A function of the App, or another one that chooses between screens."""
    return n.startswith(("xp_app_", f"<{APP}App>::")) or sum(child.endswith("::render") for child in direct[n]) > 1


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


def aligned_recorder(block, address, resource):
    """A page-aligned callback has a zero low word. Objdump prints mv without the symbol."""
    if not address or address & 0xfff:
        return []
    lines = viewer_page.mentions(block, f"{address:x}", resource)
    return [f"{address:#x} <{resource}>", *lines] if lines else []


def header_painter(outgoing):
    """The recorder measures after sampling. Keep its live frame on every paint path."""
    head, measure = HEADER
    painters = [name for name in outgoing(head)
                if name.startswith(head + "::{closure#") and measure in outgoing(name)]
    require(len(painters) == 1 and measure not in outgoing(head), f"Review list header paint: {painters}")
    return painters[0]


def headers(im, render, absent=frozenset()):
    """The path to the header of each screen, from its Session::render down to HEADER[-1].

    `absent` names the screens that the comparison image paints without this frame. The list must be exact.
    """
    found = {}
    if not linked(im.frame):
        return found
    direct = set(im.outgoing(render[-1])) & set(im.frame)  # Screens that the App calls by name.
    sessions = [n for n in im.blocks if n.endswith(" as xp_ffi::app::Session>::render")] + sorted(direct)
    unlinked = {name for name, (resource, _) in SCREENS.items() if resource not in im.frame}
    require(not absent or unlinked == absent,
            f"Screens without a recorder: new {sorted(unlinked - absent)}, gone {sorted(absent - unlinked)}")
    for resource in dict.fromkeys(resource for name, (resource, _) in SCREENS.items() if name not in absent):
        # Screens with one record share their resource function (scene/shown_list.rs).
        group = "+".join(name for name, line in SCREENS.items() if line[0] == resource)
        address = im.objects.get(resource, (0, 0))[0] if im.blocks else 0
        owners = {}
        for n, block in im.blocks.items():
            named = f" <{resource}>" in block
            aligned = [] if named else aligned_recorder(block, address, resource)
            if (named or aligned) and set(im.outgoing(n)) & set(INSTALL):
                owners[n] = aligned
        require(owners, f"Missing the recorder of {group}")
        leaf = deepest(resource, HEADER[-1], im.outgoing, im.frame)
        for owner in owners:
            if owner in ENTERED:
                continue
            starts = [path for n in sessions if (path := deepest(n, owner, im.outgoing, im.frame))]
            # The renderer calls these screens itself, without a Session.
            own = deepest(render[-1], owner, im.outgoing, im.frame)
            require(starts or own, f"No screen shows {owner}")
            install, = set(im.outgoing(owner)) & set(INSTALL)
            for a, b in zip((owner, install, *RECORDING[1:]), (install, *RECORDING[1:])):
                im.edge(a, b)
            im.indirect(SCENE, resource, r"\w+", owners[owner] or im.initializer(owner, resource))
            for path in starts if leaf else ():
                if path[0] in direct:
                    im.edge(render[-1], path[0])
                else:
                    im.indirect(render[-1], path[0], r"\w+", [f"Session::render of {group}"])
                found[f"{group}/{path[0]}/{owner}"] = [*render, *path, install, *RECORDING[1:], *leaf]
            if own and leaf:
                for a, b in zip(own, own[1:]):
                    im.edge(a, b)
                found[f"{group}/{own[1]}/{owner}"] = [*render[:-1], *own, install, *RECORDING[1:], *leaf]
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
    check_copies()
    return installers(direct)


def foreign_feed(slot, chain, shows):
    """The panel reads the frame only below a function that shows it, which ends the loan itself.
    Such a refresh can first write the baseline of an older toolbar from its own feed."""
    installed = any(n in shows for n in chain) and not any(n.startswith(toolbar.FINISH) for n in chain)
    return installed != slot.startswith(OWNER + ".")


def bind(edge, callback, popup_facts, copies, folded):
    """The stored calls of the frame. `edge` belongs to one screen, `callback` to every route.

    The linker can keep one body for the equal functions of two screens (`folded`, linked.py: aliases).
    """
    recorders = {**SCREENS, **{group: COPIES[group][2:] for group in copies.groups}}
    for group, (resource, valid) in recorders.items():
        edge(group, SCENE, resource, "ui_plan.rs:")
        edge(group, SCENE, folded.get(valid, valid), "ui_plan.rs:")
        for draw in CUSTOM.get(group, ()):
            edge(group, DRAW, draw, "scene/list/leaves.rs:")
    callback(FACTS, popup_facts, "")
    line, = (i for i, text in enumerate((ROOT / SOURCE).read_text().splitlines(), 1) if "(request.refresh)(native)" in text)
    callback(SUBMIT, popups.FAST, f"scene/list/layered.rs:{line}")


class Lazy(dict):
    """Endings that are measured when a route reaches them."""

    def __getitem__(self, name):
        value = super().__getitem__(name)
        return value() if callable(value) else value


class Copies:
    """The sleep copies of one image, and the stored calls around them."""

    def __init__(self, functions, direct, blocks, elf, traces):
        self.groups = [group for group, line in COPIES.items() if line[0] in functions]
        if not linked(functions):
            require(self.groups in ([], [KIT]), f"No frame below the sleep copies {self.groups}")
            self.groups = []
        lost = {group for group in COPIES if group != KIT} - set(self.groups)
        require(not lost, f"Unlinked sleep copy: {sorted(lost)}")
        self.direct, self.blocks, self.elf = direct, blocks, elf
        self.names = {int(row["address"], 16): name for name, row in functions.items()}
        self.calls = stored_calls(traces, blocks)
        self.tables = self.screens(functions) if self.groups else {}
        captures = [n for n in direct if n.startswith(CAPTURE)]
        require(bool(captures) == bool(self.groups), f"Review the sleep copies: {captures}, {self.groups}")

    def words(self, name, count):
        """The constants that one function takes the address of."""
        block = self.blocks[name]
        references = set(re.findall(r"# (\w+) <([^\n]*)>", block))
        # At a 4 KiB boundary objdump prints addi rd,rd,0 as mv without
        # the address comment. The caller still checks the linked table words.
        pages = re.findall(r"lui\s+(\w+),0x([0-9a-f]+)\n[^\n]*\smv\s+\1,\1(?=\n|$)", block)
        references.update((page + "000", "") for _, page in pages)
        for address, symbol in sorted(references):
            words = _elf_words(self.elf, int(address, 16), count)
            if words:
                yield address, symbol, words

    def screens(self, functions):
        """Find the sleep_copy::Screen of each line and the functions that use it."""
        at = lambda name: int(functions[name]["address"], 16)
        pairs = {(at(COPIES[group][0]), at(COPIES[group][1])): group for group in self.groups}
        found = {group: {} for group in self.groups}
        for name in self.direct:
            for address, symbol, words in self.words(name, 2) if "::" in name or name.startswith("xp_") else ():
                if group := pairs.get(tuple(words)):
                    found[group].setdefault(address, set()).add(name)
        missing = sorted(group for group, tables in found.items() if len(tables) != 1)
        require(not missing, f"Missing table of a sleep copy: {missing}")
        return {group: next(iter(tables.items())) for group, tables in found.items()}

    def owned(self, root):
        """The copies that one replay can capture."""
        below = set(reachable(self.direct, [root])) | {root}
        found = [group for group, (_, users) in self.tables.items() if users & below]
        require(bool(found) == (ADOPT in below), f"Capture without a line in list_frame.COPIES: {root}")
        return found

    def check(self, slots):
        """The two operation tables hold the functions of COPY, and every capture has a line."""
        if not self.groups:
            return {}
        at = {address: name for address, name in self.names.items()}
        full = [COPY[kind] for kind in ("band", "release", "prepare", "releasePixels", "redrawScratch", "planBytes")]
        want = {"REPEAT": full, "ONCE": [*full[:2], None, None, *full[4:]]}
        found = {symbol.removeprefix(SLEEP): dict(address=address, words=words)
                 for address, symbol, words in self.words(ADOPT, 7) if symbol.startswith(SLEEP)}
        require(found and set(found) <= set(want), f"Changed tables of the sleep copy: {sorted(found)}")
        for name, row in found.items():
            require([at.get(word) for word in row["words"][:6]] == want[name] and row["words"][6] & 255 == 0,
                    f"Changed operations of the sleep copy: {name}")
        reached = set().union(*(self.owned(root) for root in slots.values()))
        require(reached == set(self.groups), f"No replay captures {sorted(set(self.groups) - reached)}")
        return {**found, "screens": {group: address for group, (address, _) in self.tables.items()}}

    def single(self):
        """The copies that can be below another list."""
        return [group for group in self.groups if group not in BELOW | TOP]

    def lent(self, rows):
        """The rows that a page or a list can lend to the dialog above it, by kind."""
        return {kind: set(names) | ({COPY[kind]} if self.groups else set()) for kind, names in rows.items()}

    def leaves(self, root):
        """The closures that describe the commands of the ready-made copy."""
        below = set(reachable(self.direct, [root])) | {root}
        made = {n for n in below if n.startswith(CAPTURE) and SLEEP + "described" in n}
        if not made:
            return set()
        found = set()
        for name in [n for n in below if made & self.direct[n]] + sorted(made):
            for _, _, words in self.words(name, 5):
                # The table of a `dyn FnMut`: drop, size, alignment, call_once, call_mut.
                if words[2] in (1, 2, 4, 8) and words[1] < 256 and "call_once" in self.names.get(words[3], ""):
                    found.add(self.names[words[4]])
        return found

    def described(self, root):
        """The closures that name the leaves of a screen of scene/shown_list.rs."""
        found = set()
        for name in set(reachable(self.direct, [root])) | {root}:
            for _, _, words in self.words(name, 6):
                # The table of a `dyn Fn(u32)`: drop, size, alignment, call_once, call_mut, call.
                if "FnOnce<(u32,)>>::call_once" in self.names.get(words[3], ""):
                    found.add(self.names[words[5]])
        return found

    def bind(self, edge, callback, turn, roots, parents):
        """Join each stored call. `parents` are the rows that a list or a page can lend."""
        if not self.groups:
            return
        for name in sorted(self.calls["turn"]):
            callback(name, turn, "scene/list/sleep_copy.rs:")
        for group in self.groups:
            record, destroy, *_ = COPIES[group]
            for role, target in (("record", record), ("destroy", destroy)):
                require(self.calls[role], f"Missing stored call of a sleep copy: {role}")
                for name in sorted(self.calls[role]):
                    edge(group, name, target, "scene/list/sleep_copy.rs:")
        for group in (group for group, line in SCREENS.items() if line[0] == ASKS[0]):
            again = [rebuild for name, (_, rebuild) in kept_routes.RECORDED.items() if kept_routes.RUST[name] == group]
            closures = {name for root in (roots[group], *again) for name in self.described(root)}
            require(len(closures) == 1 + len(again), f"Review the leaves of {group}: {sorted(closures)}")
            for name in ASKS:
                for target in sorted(closures):
                    edge(group, name, target, "scene/shown_list.rs:")
        for group, root in roots.items():
            if ADOPT not in reachable(self.direct, [root]):
                continue
            leaves = self.leaves(root)
            require(bool(leaves) == (KIT in self.owned(root)), f"Missing the leaves of the sleep copy of {group}")
            for name in sorted(self.calls["leaf"]) if leaves else ():
                for target in sorted(leaves):
                    edge(group, name, target, "scene/list/sleep_copy.rs:")
        own = set(COPY.values())
        for group in sorted(BELOW):
            require(group in SCREENS or group in COPIES, f"Rows below an unknown list: {group}")
            for role in ROWS:
                for name in sorted(self.calls[role]):
                    for target in sorted(parents[role] - own | ({COPY[role]} if self.single() else set())):
                        edge(group, name, target, "scene/list/")

    def endings(self, behind, group, root, size):
        """Continue in the recorder of the copy. The first result holds for each stored call of its
        rows, the second for the calls of one function."""
        def deepest(kind, groups):
            found = [behind(f"{name}.DetachedRows.{kind}", None, True)[None] for name in groups]
            return max(found, key=lambda tail: size(tail[0]) + tail[1])

        if not self.groups:
            return {}, {}
        if group in COPIES:
            nested = {}
        else:
            nested = {name: (lambda kind=kind: {None: deepest(kind, self.groups)}) for kind, name in COPY.items()}
        tails = {}
        if group in BELOW and self.single():
            tails = {(name, COPY[role]): deepest(role, self.single()) for role in ROWS for name in self.calls[role]}
        if group in SCREENS and (own := self.owned(root)):
            # The function that captures prepares its own copy at once and drops it after a refusal.
            # With First::Later it calls neither.
            tails.update({(name, COPY[kind]): deepest(kind, own) for kind in ("prepare", "release")
                          for name in {root, *reachable(self.direct, [root])}
                          if {ADOPT, COPY[kind]} <= self.direct[name]})
        return nested, tails


def stored_calls(traces, blocks):
    """The functions with each kind of stored call in layered.rs and sleep_copy.rs. A new call stops the audit."""
    found = {role: set() for lines in STORED.values() for role in lines.values() if role}
    text = {path: (ROOT / path).read_text().splitlines() for path in STORED}
    for name, calls in traces.items():
        for pc, _, places in calls:
            path, _, line = places[0].split(" ")[0].rpartition(":")
            source = next((known for known in STORED if path.endswith(known.split("src/", 1)[1])), None)
            if not source or re.search(rf"^{pc}:\s+\w+\s+jr\s+t0$", blocks[name], re.M):
                continue  # The last is the return of outlined code.
            code = text[source][int(line) - 1]
            roles = [role for part, role in STORED[source].items() if part in code]
            require(len(roles) == 1, f"Review the stored call at {source}:{line} in {name}: {code.strip()}")
            if roles[0]:
                found[roles[0]].add(name)
    return found


def once(root, children, direct):
    """The calls of a replay for a visitor or a one-time capture: no sleep copy.

    The replay takes a copy only for a repeatable capture, which has no visitor. A replay that
    ignores `repeat` lends the rows of its copy to a visitor too, so it keeps all its calls.
    """
    copies = {n for n in children if any(c.startswith(CAPTURE) for c in reachable(direct, [n]))}
    if copies:
        head = f'extern "C" fn {root}('
        body, = (text.split(head)[1].split("\n}\n")[0] for path in (ROOT / "rust/crates/xp-ffi/src/app").rglob("*.rs")
                 if head in (text := path.read_text()))
        body = " ".join(body.split())
        if re.match(r"[^)]*\b_(repeat)?: bool", body):
            return children
        require("visit.is_some() != out.is_null()" in body and len(re.findall(r"copy(?:_above)?\(", body)) == 1
                and re.search(r"if repeat && !out\.is_null\(\)(?:[^;]*|[^{}]*\{[^}]*)\bcopy(?:_above)?\(", body), f"Review the sleep copy of {root}")
    return children - copies


# The screens that check the request in a shared helper: file under app/ and the text that a copy depends on.
SHOWN = ("scene/shown_list.rs", "(!raw.is_null() && visit.is_some() == out.is_null()")
KO_GUARD = [("koreader_view/replay.rs", text) for text in (
    "visit.is_some() != rows.is_null() { return None;", "self.repeat = repeat && !rows.is_null();",
    "if self.repeat { return shown_list::copy(")]
GUARDS = {
    "xp_transfer_replay": [SHOWN, ("transfer/paint/bands.rs",
                                   "if !out.is_null() && (repeat || shown_list::for_sleep(out)) { return keep(")],
    "xp_update_replay": [SHOWN, ("updates/replay.rs", "if repeat && !out.is_null() { return keep(")],
    "xp_details_replay": [SHOWN, ("catalog/details/page/replay.rs",
                                  "if repeat && !out.is_null() { let own = &shown.slot; return sleep_copy::capture(")],
    **dict.fromkeys(("xp_ko_settings_replay", "xp_catalog_replay", "xp_manual_sync_replay", "xp_hub_replay",
                     "xp_opds_replay", "xp_plugin_catalog_replay"), KO_GUARD),
}


def guarded(n, root, direct):
    """The calls of `n` below a replay of GUARDS without its sleep copy, as in once(). None: no copy here."""
    copies = {c for c in direct[n] if c.startswith(CAPTURE)}
    if not copies:
        return None
    require(root in GUARDS, f"Review the sleep copy of {root}")
    for path, text in GUARDS[root]:
        source = " ".join((ROOT / "rust/crates/xp-ffi/src/app" / path).read_text().split())
        require(source.count(text) == 1, f"Review the sleep copy of {root}: {path}")
    return direct[n] - copies


def outgoing(n, children, edges, visitor):
    """The calls of one function on the route of a screen. None leaves it to the general rules."""
    if n == SCENE:
        return set(edges[n])
    if n == LEND:
        # A visitor reads the rows of the live frame. A copy never calls one.
        return children - {GIVE} | {visitor} if visitor else children - {PAINT, POPUP}
    if n == popups.POPUP_VISIT:
        # The frame gets the request while its rows are live.
        return {c for c in children if not c.startswith("ListBandPresentation::popup(")} | {POPUP}
    require(not n.startswith("BaseTheme::drawHeader("), "Review a list header without a sample")
    if n.startswith("BaseTheme::applyHeaderStatus("):
        # The leaves of the frame always pass a sample (SAMPLED). They take it before, in
        # xp_native_list_status, which keeps its own route.
        return {c for c in children if not c.startswith(STATUS)}
    return None


def slots(frames):
    """The stored calls of the frame, in the form of the policy slots in replay.py."""
    if not linked(frames):
        return {}
    # PAINT and POPUP have no slot: the route of each screen follows them (outgoing, replay.py).
    names = {f"{OWNER}.DisplaySource.paint": FEED,
             **{f"{OWNER}.DetachedRows.{kind}": name for kind, name in OPERATIONS.items()},
             **{f"{group}.DetachedRows.{kind}": name for group, line in COPIES.items()
                if line[0] in frames for kind, name in COPY.items()}}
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
    # A dialog, the QR code and the keyboard lend only copied rows. They record nothing in a replay.
    found |= {group for group in set(SCREENS) & set(below) if ADOPT in below[group]}
    require(found == set(SCREENS), f"Review the screens of the Rust list frame: no line {sorted(found - set(SCREENS))}, "
            f"no screen {sorted(set(SCREENS) - found)}")
    callers = {n for n, children in direct.items() if children & set(ENTRIES)} - set(ENTRIES)
    # A sleep copy records its list again below the function of its line, a kept list below its table.
    others = [*(line[0] for line in COPIES.values()), *filter(None, (again for _, again in kept_routes.RECORDED.values()))]
    copies = set(reachable(direct, others)) | set(others)
    # A kept list records its picture again in the module of its line.
    modules = tuple(line[0].rpartition("::")[0] + "::" for line in SCREENS.values())
    kept = {n for n in callers if n.removeprefix("<").startswith(modules)}
    unknown = callers.difference(copies, kept, *(below[group] for group in found))
    require(not unknown, f"Another caller of the Rust list frame: {sorted(unknown)}")


def check_repeat(root=ROOT):
    """Only xp_native_sleep_capture passes repeat = true to the replay of a shown source."""
    text = lambda path: " ".join((root / path).read_text().split())
    source, overlay = text("lib/GfxRenderer/PresentationSource.h"), text("rust/crates/xp-ffi/src/app/scene/overlay.rs")
    require("bool captureDetachedRows(DetachedRows& out, bool repeat = false) const" in source
            and "{ return replay(owner, use, context, nullptr, false); }" in source, "Review the requests of PresentationSource")
    calls = {}
    for folder in ("src", "lib"):
        for path in sorted((root / folder).rglob("*")):
            if path.suffix in (".cpp", ".h") and (found := re.findall(r"(?:->|\.)captureDetachedRows\(([^)]*)\)", path.read_text())):
                calls[str(path.relative_to(root))] = found
    require(calls == {"src/main.cpp": ["rows"], "src/activities/boot_sleep/SleepRows.cpp": ["rows, repeat"]},
            f"Review the captures of a shown source: {calls}")
    # The layer: above passes false, capture hands on its own flag. show passes false,
    # and xp_popup_layer_rows the flag of the capture that reads the layer.
    asked = re.findall(r"\.replay\)\((.*?)\)(?=[ ;&])", overlay)
    require([re.split(r",\s*", call.rstrip(", "))[-1] for call in asked] == ["repeat", "false"]
            and sorted(re.findall(r"= capture\(&layer, (\w+),", overlay)) == ["false", "false", "repeat"],
            f"Review the requests of the popup layer: {asked}")
    again = re.findall(r"\.replay\)\((.*?)\)(?=[ ;&])", text("rust/crates/xp-ffi/src/app/scene/shown.rs"))
    require([re.split(r",\s*", call.rstrip(", "))[-1] for call in again] == ["false"],
            f"Review the request to send a screen again: {again}")


def check_plain(paths, direct, roots, option, submitters, excluded, root=ROOT):
    """No request with options reaches a screen of PLAIN, so its receipt holds only messages.

    One function builds a request with options. Each route through it must be excluded
    from the list of the screen, because the submitter accepts only its own list.
    """
    callers = lambda name: {n for n, children in direct.items() if name in children}
    entries = {n.partition("(")[0] for n in callers(popups.SUBMIT)}
    require(entries <= {APP + "popup::over_bands"},
            f"Review the callers of the popup entry: {sorted(entries)}")
    require(callers(popups.ABOVE) <= {popups.SUBMIT, option}, f"Review the requests to a shown screen: {sorted(callers(popups.ABOVE))}")
    require(callers(option) == set(submitters), f"Review the submitters of options: {sorted(callers(option))}")
    text = lambda path: " ".join((root / path).read_text().split())
    label = text("rust/crates/xp-ffi/src/app/popup.rs")
    native = text("src/components/themes/BaseTheme.cpp")
    require(label.count("overlay::Request {") == label.count("options: ptr::null(),") == 1
            and label.count("refresh: fast,") == 1
            and native.count("PopupRequest request{message, bounds, 0, refreshPopup};") == len(re.findall(r"PopupRequest \w+\{", native)) == 1,
            "Review the popups without options")
    routes = [tuple(path) for _, path in paths[popups.ABOVE] if option in path]
    require({name for name in submitters if any(name in path for path in routes)} == set(submitters),
            "Unmeasured submitter of options")
    for group in sorted(PLAIN):
        reached = [path for path in routes if not excluded(path, "visit", roots[group])]
        require(not reached, f"Options can reach {group}: {reached[:1]}")


def module(path):
    """The Rust path of a source file of xp-ffi."""
    name = str(path).split("xp-ffi/src/", 1)[1].removesuffix(".rs").removesuffix("/mod").replace("/", "::")
    return "xp_ffi::" + name + "::"


def check_sources(root=ROOT):
    """Every file that replays through the frame holds the functions of a line in SCREENS."""
    for path, text in SAMPLED.items() if root == ROOT else ():
        require(text in (root / path).read_text(), f"Review the sample of a list header: {path}")
    folder = root / "rust/crates/xp-ffi/src"
    named = [n for line in SCREENS.values() for n in line]
    used = set()
    for path in sorted(folder.rglob("*.rs")):
        if "app/scene/list/" in str(path):
            continue  # The frame itself, with its sleep copy.
        text = path.read_text()
        if re.search(r"\blayered::(?:\{[^}]*\b)?(?:replay|reproduce)\b", text):
            place = module(path)
            hits = {n for n in named if n.startswith(place) or re.search(rf"\bfn {re.escape(n)}\(", text)}
            require(hits, f"Add the screen to list_frame.SCREENS: {path.relative_to(root)}")
            used |= hits
    return used


def check_copies(root=ROOT):
    """Every sleep_copy::Screen in the sources has a line in COPIES, and every line has one."""
    folder = root / "rust/crates/xp-ffi/src/app"
    known = {line[:2]: group for group, line in COPIES.items()}
    found = set()
    for path in sorted(folder.rglob("*.rs")):
        text = path.read_text()
        name = path.relative_to(root)
        own = set()
        for body in re.findall(r"static \w+: (?:sleep_copy::)?Screen = (?:sleep_copy::)?Screen \{([^}]*)\}", text):
            fields = dict(re.findall(r"(record|destroy): (\w+)", body))
            pair = fields.get("record"), fields.get("destroy")
            require(pair in known, f"Add the sleep copy to list_frame.COPIES: {name}: {pair}")
            own.add(known[pair])
        found |= own
        if "app/scene/list/" in str(path):
            continue
        calls = re.findall(r"sleep_copy::capture\(\s*((?:[^,]+,){4})", text)
        require(not calls or own, f"Name the sleep_copy::Screen in the file that captures it: {name}")
        if any(call.split(",")[3].strip() != "ptr::null_mut()" for call in calls):
            require(own <= BELOW, f"Add the copy with rows below it to list_frame.BELOW: {name}: {sorted(own)}")
        if re.search(r"\blayered::(?:\{[^}]*\b)?Below\b", text):
            lines = {group for group, line in {**SCREENS, **COPIES}.items()
                     if any(n.startswith(module(path)) or f"fn {n}(" in text for n in line)}
            # The screens of scene/shown_list.rs share one file. Only some of them have rows below.
            require(lines & BELOW if len(lines) > 2 else lines and lines <= BELOW, f"Add the screens with rows below them to list_frame.BELOW: {name}: {sorted(lines)}")
    require(found == set(COPIES), f"No sleep_copy::Screen for {sorted(set(COPIES) - found)}")
