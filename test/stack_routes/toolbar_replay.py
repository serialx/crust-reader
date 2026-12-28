"""The EPUB reader toolbar as a stored replay, on the linked X3 image.

app/epub/toolbar_bands.rs publishes one receipt on every panel.
xp_toolbar_replay records the toolbar over a rebuilt page (direct.rs). While
the panel still owes the baseline of a toolbar, it lends the rows of that
pending update instead (pending.rs), and the SDK gives its reference back
through DeferredBaseline.release.
Paths are relative to rust/crates/xp-ffi/src/app/epub unless qualified.
"""

from collections import defaultdict
from hashlib import sha256
from pathlib import Path
import re

from graph_inventory import reachable
from linked import ConfigError, _elf_words, require
import popup_layer as popups

DIRECT, ONCE, REPEAT, PENDING = GROUPS = ("Toolbar", "ToolbarOnce", "ToolbarRepeat", "ToolbarPending")
ROOTS = ROOT, = ("xp_toolbar_replay",)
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

MODULE = "xp_ffi::app::epub::toolbar_bands::"
LIVE = MODULE + "direct::"
ROWS = "<xp_ffi::app::epub::render::actions::DetachedRows>::"
SESSION = "<xp_ffi::app::epub::EpubSession>::"
PREPARE = "xp_native_toolbar_prepare"
QUERY = "xp_native_pending_baseline"
BORROW, DELIVER = ROOT, LIVE + "deliver"  # pending.rs: borrow is inlined into the receipt.
FINISH = "freeink::FreeInkDisplay::finishResidentBaseline("
PAGE = "xp_epub_page_replay"
# toolbar_bands.rs: Prepare, and ToolbarOp in RustEpubResources.cpp. Each caller passes one constant.
DEFER_REQUEST = f"<{MODULE}pending::Frame>::defer"
REQUESTS = {DEFER_REQUEST: 0}
# The compiler can inline the helper that defers the update into the release.
KNOWN_REQUESTS = [{(DEFER_REQUEST, 0)}, {(f"<{MODULE}pending::Frame>::release", 0)}]
# Stored calls below the chapter title and the receipt. The left side ends the innermost source line.
LEAVES = {
    "epub/book_owner.rs:154": "cache_lock", "epub/book_owner.rs:164": "cache_unlock",
    "epub/book_owner.rs:193": "file_size", "epub/book_owner.rs:199": "file_seek",
    "epub/book_owner.rs:222": "file_read", "epub/logging.rs:22": "log_enabled",
    "epub/logging.rs:31": "log", "epub/render_physical.rs:48": "display_source",
    "epub/render_physical.rs:37": "render_physical_query",
}


def check_sources(root=Path(__file__).resolve().parents[2]):
    """Pin the toolbar owner, its receipt and the native parts that it calls."""
    lines = Path(__file__).with_name("toolbar-replay.sha256").read_text().splitlines()
    require(len(lines) == len(set(lines)) == 10, "Incomplete toolbar replay dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review toolbar replay: {path}")


def deliverer(functions):
    """The function that lends the rows of a shown toolbar. The compiler can inline it into the receipt."""
    return DELIVER if DELIVER in functions else ROOT


def drops(block):
    """The calls of the release word of a row table (word 1). The line table names only one of them."""
    return {m[2] for m in re.finditer(r"\blw\s+(\w+),4\(\w+\)\n(?:[^\n]*\n)?(\w+):\s+\w+\s+jalr\s+\1$", block, re.M)}


def title_locks(block, calls, lock, unlock):
    """Identify both model calls without depending on addr2line's inline names.

    The innermost source line survives even when GNU addr2line drops a frame.
    Check it against the Runtime load feeding each jalr (app/abi.rs, words 30/31).
    """
    slots = {"epub/mod.rs:302": (120, lock), "epub/mod.rs:299": (124, unlock)}
    found = {}
    for pc, _, locations in calls:
        line = locations[0].split(" ")[0]
        for source, (offset, target) in slots.items():
            if line.endswith(source):
                load = rf"^\w+:\s+\w+\s+lw\s+(\w+),{offset}\(\w+\)\n{pc}:\s+\w+\s+jalr\s+\1$"
                require(re.search(load, block, re.M), f"Wrong toolbar model slot at {pc}, expected {offset}")
                found[pc] = target
    require(list(found.values()) == [lock, unlock], f"Missing or reordered toolbar model calls: {found}")
    return found


def check_slots(slots):
    actual = {slot: name for group in slots.values() for slot, name in group.items()
              if slot.partition(".")[0] in GROUPS}
    require(actual == SLOTS, f"Review toolbar bindings: {actual}")


def feed_store(body, lines):
    """Direct::new writes DisplaySource.paint at byte 80 of its result."""
    if len(lines) != 1:
        return False
    load = re.search(r"\b(?:addi|mv)\s+(\w+),\1(?:,-?\d+)? # ", lines[0])
    if not load:
        return False
    reg = load[1]
    for line in body.partition(lines[0])[2].splitlines()[1:]:
        # The only intervening instructions in Direct::new store other fields
        # or load constants without overwriting the address or result pointer.
        insn = line.split(None, 3)
        if len(insn) != 4:
            return False
        op, operands = insn[2:]
        dest, _, value = operands.partition(",")
        if op == "sw" and dest == reg:
            return value == "80(s0)"
        if op == "sw" and value.endswith("(s0)") and value != "80(s0)":
            continue
        if op != "li" or dest in (reg, "s0"):
            return False
    return False


def table_address(block, symbols, table):
    """Match the linked table to the load, including a zero ADDI printed as mv."""
    name = LIVE + table
    symbol = re.compile(r"([0-9a-f]+) 0000001c [rR] " + re.escape(name))
    addresses = [int(m[1], 16) for line in symbols if (m := symbol.fullmatch(line))]
    require(len(addresses) == 1, f"Missing toolbar symbol {table}")
    address, = addresses
    refs = set(re.findall(r"# (\w+) <" + re.escape(name) + ">", block))
    require(not refs or refs == {f"{address:x}"}, f"Wrong toolbar table {table}")
    high = (address + 0x800) >> 12
    low = address - (high << 12)
    # objdump omits the symbol comment at a 4 KiB boundary. Require the
    # consecutive instruction words, with one register for both halves.
    last = (rf"addi\s+\3,\3,{low} # {address:x} <{re.escape(name)}>" if low else r"mv\s+\3,\3")
    load = re.compile(rf"^([0-9a-f]+):\s+([0-9a-f]{{8}})\s+lui\s+(\w+),0x{high:x}\n"
                      r"([0-9a-f]+):\s+([0-9a-f]{8})\s+" + last + "$", re.M)
    for match in load.finditer(block):
        pc, upper, _, next_pc, lower = match.groups()
        rd = (int(upper, 16) >> 7) & 31
        if (rd and int(next_pc, 16) == int(pc, 16) + 4
                and int(upper, 16) == (high << 12 | rd << 7 | 0x37)
                and int(lower, 16) == ((low & 0xfff) << 20 | rd << 15 | rd << 7 | 0x13)):
            return address
    raise ConfigError(f"Missing toolbar table {table}")


def evidence(functions, blocks, elf, symbols):
    """The writers of each stored address, both row tables and the request of each native call."""
    address = lambda name: int(functions[name]["address"], 16) if name else 0
    found = {}
    for name, writers in {
        ROOT: {MODULE + "record", SESSION + "prepare_toolbar"},  # The second one only compares it.
        PAINT: {deliverer(functions)},
        PENDING_PAINT: {BORROW},
        FEED: {f"<{MODULE}pending::Direct>::new"},
        BASELINE: {f"<{MODULE}pending::Frame>::new", MODULE + "pending::pending"},
    }.items():
        ref = f'# {functions[name]["address"]} <{name}>'
        actual = {n: [line for line in body.splitlines() if ref in line] for n, body in blocks.items() if ref in body}
        require(set(actual) == writers, f"Review writers of {name}: {sorted(actual)}")
        if name == FEED:
            writer, = writers
            require(feed_store(blocks[writer], actual[writer]), "Review toolbar feed store")
        found[name] = actual
    band, release = OPERATIONS["band"], OPERATIONS["release"]
    for table, names in {
        "ONCE": (band, release, None, None, None, BYTES),
        "REPEATED": (band, release, OPERATIONS["prepare"], OPERATIONS["releasePixels"], None, BYTES),
    }.items():
        words = _elf_words(elf, table_address(blocks[ROOT], symbols, table), 7)
        require(words and words[:6] == [address(n) for n in names] and words[6] & 255 == 1,
                f"Changed toolbar table {table}")
        found[table] = words
    found["requests"] = popups.requests(blocks, PREPARE)
    require(found["requests"] in KNOWN_REQUESTS, f"Review toolbar requests: {sorted(found['requests'])}")
    found["requests"] = sorted(found["requests"])  # The report is JSON.
    # RustEpubResources.cpp: this leaf only reads the pending baseline of the display.
    found["query"] = sorted(n for n, body in blocks.items() if f"<{QUERY}>" in body and n != QUERY)
    require(found["query"] == [MODULE + "pending::pending"] and not re.search(r"\s(?:jalr?|call|tail)\s", blocks[QUERY]),
            f"Review toolbar baseline query: {found['query']}")
    return found


class Routes:
    """Edges of the receipt and the pending update."""

    def __init__(self, functions, direct, traces, one, bind, leaves, fresh, pages, page_slots, visitors, blocks):
        self.direct, self.fresh, self.pages, self.names = direct, fresh, pages, page_slots
        self.deliver = deliverer(functions)
        self.fixed = defaultdict(set)
        bound = defaultdict(set)
        self.reset = popups.RESET  # See replay_reader.py.
        self.page = {kind: {n for n in names if n.startswith("xp_epub_")} for kind, names in pages.items()}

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
        # Detached::open rebuilds the page, never the labels above it.
        opened, rows = f"<{LIVE}Detached>::open", "render/actions.rs:"
        call(opened, "direct.rs:384", {PAGE}, True)
        call(ROWS + "prepare", rows + "141", pages["prepare"])
        call(self.reset, popups.RESET_LINE, pages["release"])
        call(OPERATIONS["band"], rows + "126", self.page["band"], True)
        call(OPERATIONS["releasePixels"], rows + "154", self.page["releasePixels"], True)
        call(PAINT, rows + "126", {OPERATIONS["band"]})
        call(self.deliver, rows + "131", set())  # These rows lend no scratch.
        for caller, line in ((self.deliver, "direct.rs:497"), (BORROW, "pending.rs:334")):
            call(caller, line, set(visitors))
        self.dropped = self.reset
        if self.deliver == ROOT:
            # With deliver, the compiler also inlines the drop of the rows of the receipt.
            self.dropped, dropped = OPERATIONS["release"], drops(blocks[ROOT])
            require(len(dropped) == 2 and self.reset not in direct[ROOT], f"Review the drops of the receipt: {sorted(dropped)}")
            call(ROOT, rows + "159", {self.dropped}, True)
            bound[ROOT] |= dropped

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
        title_reader = one(device + "title::", ">")
        model = title_locks(blocks[title_reader], traces[title_reader], lock, unlock)
        self.fixed[title_reader].update(model.values())
        bound[title_reader].update(model)
        graph = {n: direct.get(n, set()) | self.fixed.get(n, set()) for n in {*direct, *self.fixed}}
        for caller in sorted(reachable(graph, {*SLOTS.values(), receive})):
            for pc, _, loc in traces.get(caller, ()):
                line = loc[0].split(" ")[0]
                target = next((leaves[field] for end, field in LEAVES.items() if line.endswith(end)), None)
                if target:
                    self.fixed[caller].add(target)
                    bound[caller].add(pc)
            if caller.startswith("xp_toolbar_") or MODULE in caller:
                missing = {pc for pc, _, _ in traces.get(caller, ())} - bound[caller]
                require(not missing, f"Unbound call in the toolbar replay: {caller} {sorted(missing)}")

    def outgoing(self, n, visitor):
        """Callees of n below the receipt. None leaves n to the shared rules of replay.py."""
        children = self.direct[n] | self.fixed.get(n, set())
        if n in (self.deliver, BORROW):
            return children | ({visitor} if visitor else set())
        if n == PREPARE:
            return set()  # A receipt never defers a baseline.
        if n == PAINT:
            return children | {OPERATIONS["band"]}
        if n == self.reset:
            return children | self.page["release"]
        if n == ROWS + "prepare":
            return children | self.page["prepare"]
        if n == "xp_ui_plan_scene":
            return self.scene
        return children if n in self.fixed or n.startswith("xp_toolbar_") else None

    def rows(self, n, kind):
        """The rows of a stored native call below the receipt."""
        if kind == "PresentationRows.paint":
            return {PAINT, PENDING_PAINT}
        # Both adopt a fresh output.
        require(n in (self.fresh, "xp_native_splash_adopt"), f"Unresolved rows in the toolbar replay: {n} {kind}")
        return set()

    def below_receipt(self, behind, root):
        """Continue into the page once per receipt.

        The page is prepared while it is captured. Only a later sleep picture,
        which starts at a prepare of the finished rows, rebuilds its strip.
        """
        def deepest(slot):
            return behind(slot, None, True, False)[None]

        rebuild = root == OPERATIONS["prepare"]
        nested = {name: {None: deepest(self.names[name]) if kind != "prepare" or rebuild else ((name,), 0)}
                  for kind, group in self.pages.items() for name in group}
        tails = {}
        if root in ROOTS:
            nested[PAGE] = {None: deepest("EpubPage.ReaderAction.page")}
            tail, extra = deepest(REPEAT + ".DetachedRows.release")
            tails[self.deliver, self.dropped] = ((self.dropped, *tail), extra) if self.dropped == self.reset else (tail, extra)
        return nested, tails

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
