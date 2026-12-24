"""The EPUB reader toolbar as a stored replay, on the linked X3 image.

app/epub/toolbar_bands.rs publishes one of two receipts. xp_toolbar_replay
records the direct toolbar over a rebuilt page (direct.rs). The list toolbar
copies its scene through captureSleepList (list.rs). An X3 with either
controller can be linked to this image, so both are charged everywhere.
While the panel still owes the baseline of a toolbar, both lend the rows of
that pending update instead (pending.rs), and the SDK gives its reference
back through DeferredBaseline.release.
Paths are relative to rust/crates/xp-ffi/src/app/epub unless qualified.
"""

from collections import defaultdict
from hashlib import sha256
from pathlib import Path
import re

from graph_inventory import reachable
from linked import _elf_words, require

DIRECT, ONCE, REPEAT, LIST, PENDING = GROUPS = (
    "Toolbar", "ToolbarOnce", "ToolbarRepeat", "ToolbarList", "ToolbarPending")
ROOT, LIST_ROOT = ROOTS = ("xp_toolbar_replay", "xp_toolbar_list_replay")
RELEASED = "DeferredBaseline.release"
FEED = "xp_toolbar_feed"
PAINT, PENDING_PAINT = "xp_toolbar_paint", "xp_toolbar_pending_paint"
BASELINE = "xp_toolbar_baseline_release"
OPERATIONS = {"band": "xp_toolbar_band", "release": "xp_toolbar_release",
              "prepare": "xp_toolbar_prepare", "releasePixels": "xp_toolbar_release_pixels"}
BYTES = "xp_toolbar_plan_bytes"
SLOTS = {
    DIRECT + ".PresentationSource.replay": ROOT,
    DIRECT + ".PresentationRows.paint": PAINT,
    DIRECT + ".DisplaySource.paint": FEED,
    LIST + ".PresentationSource.replay": LIST_ROOT,
    PENDING + ".PresentationRows.paint": PENDING_PAINT,
    PENDING + "." + RELEASED: BASELINE,
    ONCE + ".DetachedRows.band": OPERATIONS["band"],
    ONCE + ".DetachedRows.release": OPERATIONS["release"],
    ONCE + ".DetachedRows.planBytes": BYTES,
    **{f"{REPEAT}.DetachedRows.{kind}": name for kind, name in OPERATIONS.items()},
    REPEAT + ".DetachedRows.planBytes": BYTES,
}
# Only a repeatable capture installs these (direct.rs: REPEATED).
REPEATABLE = {OPERATIONS["prepare"], OPERATIONS["releasePixels"]}

ANON = "(anonymous namespace)::"
MODULE = "xp_ffi::app::epub::toolbar_bands::"
LIVE = MODULE + "direct::"
ROWS = "<xp_ffi::app::epub::render::actions::DetachedRows>::"
SESSION = "<xp_ffi::app::epub::EpubSession>::"
PREPARE = "xp_native_toolbar_prepare"
UPDATE = f"<{MODULE}pending::Update>"
QUERY = "xp_native_pending_baseline"
DROP = f"<{MODULE}pending::Update as core::ops::drop::Drop>::drop"
BORROW, DELIVER = MODULE + "pending::borrow", LIVE + "deliver"
CAPTURE = f"<{MODULE}list::Receipt>::capture"
FINISH = "freeink::FreeInkDisplay::finishResidentBaseline("
PAGE, READER = "xp_epub_page_replay", "xp_epub_reader_replay"
# toolbar_bands.rs: Prepare, and ToolbarOp in RustEpubResources.cpp. Each caller passes one constant.
DIALOG_REQUEST = MODULE + "prepare::<" + MODULE + "Dialog>"
DEFER_REQUEST = MODULE + "prepare::<" + MODULE + "pending::Defer>"
REQUESTS = {
    DIALOG_REQUEST: 0,
    f"<{MODULE}pending::Frame>::prepare": 1,
    PENDING_PAINT: 2,
    f"<{MODULE}pending::Frame>::release": 3,
    DROP: 4,
    DEFER_REQUEST: 5,
    CAPTURE: 6,
}
# The compiler can inline the dialog helper into both of its callers. They pass the same constant.
INLINED_REQUESTS = {n: op for n, op in REQUESTS.items() if n != DIALOG_REQUEST} | {
    MODULE + "record": 0,
    f"<{LIVE}recipe::Receipt>::record::<{LIVE}Device<{LIVE}Unstaged>>::{{closure#0}}": 0,
}
# It can also inline the helper that defers the update into the release, which then makes both requests.
KNOWN_REQUESTS = [known for table in (REQUESTS, INLINED_REQUESTS) for known in (
    set(table.items()),
    set(table.items()) - {(DEFER_REQUEST, 5)} | {(f"<{MODULE}pending::Frame>::release", 5)},
)]
# Stored calls below the chapter title and the receipt. The left side ends the innermost source line.
LEAVES = {
    "epub/book_owner.rs:135": "cache_lock", "epub/book_owner.rs:145": "cache_unlock",
    "epub/book_owner.rs:174": "file_size", "epub/book_owner.rs:180": "file_seek",
    "epub/book_owner.rs:203": "file_read", "epub/book_owner/log.rs:20": "log_enabled",
    "epub/book_owner/log.rs:76": "log", "epub/render_physical.rs:48": "display_source",
    "epub/render_physical.rs:37": "render_physical_query",
}


def check_sources(root=Path(__file__).resolve().parents[2]):
    """Pin the toolbar owner, its receipts and the native parts that it calls."""
    lines = Path(__file__).with_name("toolbar-replay.sha256").read_text().splitlines()
    require(len(lines) == len(set(lines)) == 15, "Incomplete toolbar replay dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review toolbar replay: {path}")


def check_slots(slots):
    actual = {slot: name for group in slots.values() for slot, name in group.items()
              if slot.partition(".")[0] in GROUPS}
    require(actual == SLOTS, f"Review toolbar bindings: {actual}")


def evidence(functions, blocks, elf):
    """The writers of each stored address, both row tables and the request of each native call."""
    address = lambda name: int(functions[name]["address"], 16) if name else 0
    found = {}
    for name, writers in {
        ROOT: {MODULE + "record", SESSION + "prepare_toolbar"},  # The second one only compares it.
        LIST_ROOT: {f"<{MODULE}pending::Frame>::prepare"},
        PAINT: {DELIVER},
        PENDING_PAINT: {BORROW},
        FEED: {f"<{MODULE}pending::Direct>::new"},
        BASELINE: {f"<{MODULE}pending::Frame>::new", MODULE + "pending::pending"},
    }.items():
        ref = f'# {functions[name]["address"]} <{name}>'
        actual = {n: [line for line in body.splitlines() if ref in line] for n, body in blocks.items() if ref in body}
        require(set(actual) == writers, f"Review writers of {name}: {sorted(actual)}")
        found[name] = actual
    band, release = OPERATIONS["band"], OPERATIONS["release"]
    for table, names in {
        "ONCE": (band, release, None, None, None, BYTES),
        "REPEATED": (band, release, OPERATIONS["prepare"], OPERATIONS["releasePixels"], None, BYTES),
    }.items():
        refs = set(re.findall(r"# (\w+) <" + LIVE + table + ">", blocks[ROOT]))
        require(len(refs) == 1, f"Missing toolbar table {table}")
        words = _elf_words(elf, int(*refs, 16), 7)
        require(words and words[:6] == [address(n) for n in names] and words[6] & 255 == 1,
                f"Changed toolbar table {table}")
        found[table] = words
    found["requests"] = requests(blocks, PREPARE)
    require(found["requests"] in KNOWN_REQUESTS, f"Review toolbar requests: {sorted(found['requests'])}")
    found["requests"] = sorted(found["requests"])  # The report is JSON.
    # RustEpubResources.cpp: this leaf only reads the pending baseline of the display.
    found["query"] = sorted(n for n, body in blocks.items() if f"<{QUERY}>" in body and n != QUERY)
    require(found["query"] == [MODULE + "pending::pending"] and not re.search(r"\s(?:jalr?|call|tail)\s", blocks[QUERY]),
            f"Review toolbar baseline query: {found['query']}")
    return found


def requests(blocks, entry):
    """Each caller of one native entry with each constant operation that it passes."""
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


class Routes:
    """Edges of the two receipts, the pending update and the copied list."""

    def __init__(self, functions, direct, traces, one, bind, leaves, dialogs, pages, page_slots, visitors):
        self.direct, self.dialogs, self.pages, self.names = direct, dialogs, pages, page_slots
        self.fixed = defaultdict(set)
        bound = defaultdict(set)
        self.reset = ROWS + "reset"
        self.page = {kind: {n for n in names if n.startswith("xp_epub_")} for kind, names in pages.items()}
        self.raster = dialogs.raster
        self.drop = one("ListBandPresentation::~ListBandPresentation(")
        layers = ANON + "prepareToolbarLayers("
        self.labels, self.below = (one(layers, f"#{i}}}::_FUN(void*, XpGlyphTarget const&)") for i in (2, 1))
        self.free = one(layers, "{lambda(void*)#1}::_FUN(void*)")
        self.dialog = one(ANON + "recordToolbarDialog(")
        self.paint, = (n for n in functions if n.startswith("void OptionPopup::paintContent<true, OptionPopup, 17u>("))
        require(self.paint in direct[self.dialog], "Changed toolbar dialog")

        def call(caller, line, targets, fixed=False):
            pcs = {pc for pc, _, loc in traces[caller] if any(l.split(" ")[0].endswith(line) for l in loc)}
            require(pcs, f"Missing toolbar call {line} in {caller}")
            for target in sorted(targets):
                bind(caller, target, line)
            bound[caller] |= pcs
            if fixed:
                self.fixed[caller] |= targets
            return targets

        saved = f"<{LIVE}Recording<{LIVE}recipe::Saved>>::"
        self.scene = (call("xp_ui_plan_scene", "ui_plan.rs:1558", {saved + "valid"})
                      | call("xp_ui_plan_scene", "ui_plan.rs:1575", {saved + "paint"}))
        # Detached::open rebuilds the page, never the labels above it. The
        # list copies the picture of the reader root, with its labels.
        opened, rows = f"<{LIVE}Detached>::open", "render/actions.rs:"
        call(opened, "direct.rs:389", {PAGE}, True)
        call(CAPTURE, "list.rs:157", {READER}, True)
        call(CAPTURE, rows + "159", pages["release"] | {dialogs.own["release"]}, True)
        call(ROWS + "prepare", rows + "141", pages["prepare"])
        call(self.reset, rows + "159", pages["release"])
        call(OPERATIONS["band"], rows + "126", self.page["band"], True)
        call(OPERATIONS["releasePixels"], rows + "154", self.page["releasePixels"], True)
        call(PAINT, rows + "126", {OPERATIONS["band"], dialogs.own["band"]})
        call(DELIVER, rows + "131", {dialogs.own["redrawScratch"]})  # The direct rows have none.
        for caller, line in ((DELIVER, "direct.rs:502"), (BORROW, "pending.rs:386")):
            call(caller, line, set(visitors))

        # The chapter title: cache reads, then the recorder inside the text loan.
        toc = "xp_ffi::app::epub::book_owner::queries::toc"
        title = SESSION + "with_chapter_title::title"
        receive, = (n for n in functions if n.startswith("xp_ffi::app::epub::book::with_text::receive::<<" + LIVE))
        call(toc, "queries.rs:177", {title}, True)
        require(direct[title] and all(n.startswith("OUTLINED_FUNCTION_") for n in direct[title]), "Changed title loan")
        self.fixed[title] = {receive}
        device = f"<{LIVE}Device<{LIVE}Unstaged> as {LIVE}recipe::Ports>::"
        facts = one("rustAppResources(", "{lambda(XpAppPopupFacts*)#1}::_FUN(XpAppPopupFacts*)")
        call(device + "actions", "direct.rs:250", {facts}, True)
        lock, unlock = (one("ActivityManager::begin(", f"{{lambda()#{i}}}::_FUN()") for i in self.locks(direct))
        graph = {n: direct.get(n, set()) | self.fixed.get(n, set()) for n in {*direct, *self.fixed}}
        for caller in sorted(reachable(graph, {*SLOTS.values(), receive})):
            for pc, names, loc in traces.get(caller, ()):
                line = loc[0].split(" ")[0]
                target = next((leaves[field] for end, field in LEAVES.items() if line.endswith(end)), None)
                if "EpubSession>::model" in names[0]:
                    target = unlock if "::Unlock " in names[0] else lock
                if target:
                    self.fixed[caller].add(target)
                    bound[caller].add(pc)
            if caller.startswith("xp_toolbar_") or MODULE in caller:
                missing = {pc for pc, _, _ in traces.get(caller, ())} - bound[caller]
                require(not missing, f"Unbound call in the toolbar replay: {caller} {sorted(missing)}")

    def outgoing(self, group, n, visitor):
        """Callees of n below a receipt. None leaves n to the shared rules of replay.py."""
        children = self.direct[n] | self.fixed.get(n, set())
        copied = group == LIST
        if n in (DELIVER, BORROW):
            scratch = {self.dialogs.own["redrawScratch"]} if copied and n == DELIVER else set()
            return children | scratch | ({visitor} if visitor else set())
        if n == PREPARE:
            return {self.dialogs.copy}  # The other requests end in edges().
        if n == PAINT:
            return children | {self.dialogs.own["band"] if copied else OPERATIONS["band"]}
        if n == self.reset:
            return children | (self.pages if copied else self.page)["release"]
        if n == ROWS + "prepare":
            return children | self.page["prepare"]
        if n == "xp_ui_plan_scene" and not copied:
            return self.scene
        return children if n in self.fixed or n.startswith("xp_toolbar_") else None

    def rows(self, group, n, kind):
        """The rows of a stored native call below a receipt."""
        if kind == "PresentationRows.paint":
            return {PAINT, PENDING_PAINT}
        if n == self.dialogs.fresh or n == "xp_native_splash_adopt":
            return set()  # Adopts a fresh output.
        found = self.dialogs.detached(n, kind, self.pages) if group == LIST else None
        require(found is not None, f"Unresolved rows in the toolbar replay: {n} {kind}")
        return found

    def entries(self):
        """Direct entries, which are not stored slots, for replay.py: behind."""
        return {f"{LIST}.rows.{kind}": self.dialogs.own[kind] for kind in OPERATIONS}

    def below_receipt(self, behind, root, flat, dialog, size):
        """Continue into the page once per receipt, and end each native request alone.

        The page is prepared while it is captured. Only a later sleep picture,
        which starts at a prepare of the finished rows, rebuilds its strip.
        """
        def deepest(slot, ready=False):
            return behind(slot, None, True, ready)[None]

        rebuild = root in (OPERATIONS["prepare"], self.dialogs.own["prepare"])
        nested = {name: {None: deepest(self.names[name]) if kind != "prepare" or rebuild else ((name,), 0)}
                  for kind, group in self.pages.items() for name in group}
        largest = lambda options: max(options, key=lambda t: size(t[0]) + t[1])
        under = lambda chain, tail: ((*chain, *tail[0]), tail[1])
        # A list with labels paints a second list, which paints the page.
        inner = under((self.raster,), largest([flat("xp_ui_plan_replay"), flat(self.below)]))
        tails = {
            (PENDING_PAINT, PREPARE): under((PREPARE, self.raster, self.labels), inner),
            (DROP, PREPARE): ((PREPARE, self.drop, self.free, self.drop), 0),
        }
        for caller, operation in (REQUESTS | INLINED_REQUESTS).items():
            if operation == 0 and PREPARE in self.direct.get(caller, ()):
                tails[caller, PREPARE] = under((PREPARE, self.dialog), dialog)
        if root in ROOTS:
            nested[PAGE] = {None: deepest("EpubPage.ReaderAction.page")}
            nested[READER] = {None: deepest("EpubPage.PresentationSource.replay")}
            release = REPEAT + ".DetachedRows.release" if root == ROOT else LIST + ".rows.release"
            tails[DELIVER, self.reset] = under((self.reset,), deepest(release))
        return nested, tails

    def measure(self, paths, sites, behind, size, ready):
        """Follow every consumer of detached rows into a finished copy of the list."""
        for n in sorted(set(paths) & set(sites)):
            for site in sites[n]:
                if site["kind"] not in OPERATIONS or site["mode"] not in ("detached", "sleep"):
                    continue
                for task, path in sorted(set(paths[n])):
                    if site["kind"] == "prepare" and ready(path):
                        tail, extra = (self.dialogs.prepare,), 0
                    else:
                        tail, extra = behind(f"{LIST}.rows.{site['kind']}", None, True)[None]
                    yield dict(task=task, prefix=path, pc=site["pc"], kind=site["kind"], tail=tail, extra=extra,
                               total=size(path + tail) + extra)

    @staticmethod
    def locks(direct):
        """ActivityManager.cpp: begin. The model lock is one critical section."""
        found = {}
        for n, children in direct.items():
            match = re.fullmatch(r"ActivityManager::begin\(.*\{lambda\(\)#(\d+)\}::_FUN\(\)", n)
            for name in ("vPortEnterCritical", "vPortExitCritical"):
                if match and children == {name}:
                    require(name not in found, f"Ambiguous model lock {name}")
                    found[name] = match[1]
        require(len(found) == 2, f"Missing model lock: {found}")
        return found["vPortEnterCritical"], found["vPortExitCritical"]
