"""X3 continuations of the dictionary pages, the lookup notice and the dialog above them.

children/publication.rs stores one root for a word selection, a definition, a
plugin description or a footnote, and another for the lookup notice, which
lends its page to the reader action labels (replay_reader.py). An open option
dialog wraps the captured page (option_popup/page.rs). Charge that whole chain
wherever a stored replay is called. Paths are relative to
rust/crates/xp-ffi/src/app/epub unless qualified.
"""

from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re

from linked import _elf_words, require
import popup_layer as popups
import replay_reader as reader

BANDS = "xp_ffi::app::epub::children::lookup_bands::"
OWNER = BANDS + "publication::"
PHYSICAL = BANDS + "publication_physical::"
REDRAW = BANDS + "redraw::"
# publication_physical.rs prepare() only calls rows_prepare(). The linker keeps one of the two names.
PREPARE = (PHYSICAL + "prepare", REDRAW + "rows_prepare")
OPTIONS = "xp_ffi::app::epub::option_popup::"
ROOT = "xp_dictionary_replay"
LOOKUP = "xp_dictionary_lookup_replay"
ROWS = OWNER + "rows"
PRESENT = OWNER + "present"
PAINT = "xp_dictionary_paint"
FEED = "xp_dictionary_feed"
COPY = f"<{OWNER}Loan>::copy"
WRAP = f"<{OPTIONS}page::Dialog>::prepare"
DIALOG_DROP = f"core::ptr::drop_glue::<alloc::boxed::Box<{OPTIONS}page::Dialog>>"
GROUPS = ("Dictionary", "Lookup", "DictionaryPage", "OptionPage")
OPERATIONS = ("band", "release", "prepare", "releasePixels")
PAGE = {"band": "xp_dictionary_page_band", "release": "xp_dictionary_page_release",
        "prepare": "xp_dictionary_page_prepare", "releasePixels": "xp_dictionary_page_release_pixels"}
DIALOG = {"band": "xp_option_page_band", "release": "xp_option_page_release",
          "prepare": "xp_option_page_prepare", "releasePixels": "xp_option_page_release_pixels",
          "planBytes": "xp_option_page_bytes"}
SLOTS = {
    "Dictionary.PresentationSource.replay": ROOT,
    "Dictionary.PresentationRows.paint": PAINT,
    "Dictionary.DisplaySource.paint": FEED,
    "Lookup.PresentationSource.replay": LOOKUP,
    **{f"DictionaryPage.Basic.{op}": PAGE[op] for op in ("band", "release")},
    **{f"DictionaryPage.DetachedRows.{op}": name for op, name in PAGE.items()},
    **{f"OptionPage.Basic.{op}": DIALOG[op] for op in ("band", "release", "planBytes")},
    **{f"OptionPage.DetachedRows.{op}": name for op, name in DIALOG.items()},
}
DETACHED = set(PAGE.values()) | set(DIALOG.values())
REPEATABLE = {table[op] for table in (PAGE, DIALOG) for op in ("prepare", "releasePixels")}
PREPARES = {PAGE["prepare"], DIALOG["prepare"]}
# Each table: band, release, prepare, releasePixels, redrawScratch, planBytes.
# A page has no plan size. page.rs adds it to the dialog's own.
TABLES = {
    OWNER + "ONCE": (PAGE["band"], PAGE["release"], None, None, None, None),
    OWNER + "REPEAT": (*(PAGE[op] for op in OPERATIONS), None, None),
    OPTIONS + "page::ONCE": (DIALOG["band"], DIALOG["release"], None, None, None, DIALOG["planBytes"]),
    OPTIONS + "page::REPEAT": (*(DIALOG[op] for op in OPERATIONS), None, DIALOG["planBytes"]),
}
# The screens that a root can show, and the only function that stores each capture.
CAPTURES = {
    REDRAW + "selection_redraw::replay": REDRAW + "selection_redraw::present",
    BANDS + "definition_bands::capture": BANDS + "definition_bands::present_page",
    REDRAW + "capture_footnote": "<xp_ffi::app::epub::children::selection_owned::Footnote>::activity_render",
}
NOTICE = {REDRAW + "capture_lookup": BANDS + "present"}
# The selected routes resolve every callback below these names.
ENDINGS = (OPTIONS + "white::oriented", "<xp_ffi::page_render::images::resident::ResidentImage>::load_overlay",
           "header_paint::paint(")


def check_sources(root=Path(__file__).resolve().parents[2]):
    """Pin the page owners, their captures and the dialog."""
    lines = Path(__file__).with_name("dictionary-replay.sha256").read_text().splitlines()
    require(len(lines) == len(set(lines)) == 15, "Incomplete dictionary page dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review dictionary page replay: {path}")


def check_slots(slots):
    actual = {slot: name for group in slots.values() for slot, name in group.items()
              if slot.partition(".")[0] in GROUPS}
    require(actual == SLOTS, f"Review dictionary page bindings: {actual}")


def references(functions, blocks, name):
    ref = f'# {functions[name]["address"]} <{name}>'
    return {n for n, body in blocks.items() if ref in body}


def table_addresses(block, table):
    """Addresses of the table in one function. The caller checks the words stored there.
    objdump gives no name when the table starts a 4 KiB page: lui, then mv of the same register.
    """
    refs = set(re.findall(r"# (\w+) <" + table + ">", block))
    pages = re.findall(r"lui\s+(\w+),0x(\w+)\n[^\n]*\smv\s+\1,\1(?=\n|$)", block)
    return refs or {page + "000" for _, page in pages}


def tables(functions, blocks, elf):
    """Read the four tables from the image, and who stores each root and capture."""
    address = lambda name: int(functions[name]["address"], 16) if name else 0
    evidence = {}
    for table, names in TABLES.items():
        refs = table_addresses(blocks[ROWS], table)
        require(len(refs) == 1, f"Missing dictionary page table {table}")
        ref, = refs
        words = _elf_words(elf, int(ref, 16), 7)
        require(words and words[:6] == [address(n) for n in names] and words[6] & 255 == 0,
                f"Changed dictionary page table {table}")
        evidence[table] = dict(address=ref, words=words)
    writers = {ROOT: {OWNER + "publish", LOOKUP}, LOOKUP: {OWNER + "publish", LOOKUP}, FEED: {PRESENT},
               PAINT: {ROOT}, **{name: {caller} for name, caller in (CAPTURES | NOTICE).items()}}
    for name, expected in writers.items():
        found = references(functions, blocks, name)
        require(found == expected, f"Review the owner of {name}: {sorted(found)}")
        evidence[name] = sorted(found)
    return evidence


def exclusion(chain, target):
    if target in REPEATABLE:
        # Only SleepRows.cpp:12 requests a repeatable capture. See the
        # same rule for the Details cover in replay_owners.py.
        if any(n.startswith("SerialScreenshotState writeSerialScreenshot") for n in chain):
            return "single-screenshot"
        if popups.transient(chain):
            return "single-popup"
    return None


def endings(data, walk, size):
    """Reuse the deepest recorded continuation of each name in ENDINGS."""
    best = {}
    for row in data["routes"].values():
        for i, n in enumerate(row["chain"]):
            if n.startswith(ENDINGS):
                best.setdefault(n, set()).add((tuple(row["chain"][i:]), row.get("terminal_extra", 0)))
    for start in ENDINGS:
        require(any(n.startswith(start) for n in best), f"No selected route reaches {start}")
    return {n: {None: max((walk.deepen(*pair) for pair in pairs), key=lambda pair: size(pair[0]) + pair[1])}
            for n, pairs in best.items()}


class Dictionary:
    """Bind the stored calls of the pages and of the dialog."""

    def __init__(self, functions, blocks, elf, one, bind, traces, labels, work):
        self.evidence = tables(functions, blocks, elf)
        self.labels = labels
        leaf = {r["field"]: r["function"] for r in
                json.loads((work / "linked-epub-leaves.json").read_text())["leaves"] if "function" in r}
        self.fixed = defaultdict(set)
        bound = defaultdict(set)

        def call(caller, targets, line, fixed=True):
            pcs = {pc for pc, _, loc in traces[caller] if any(l.split(" ")[0].endswith(line) for l in loc)}
            require(pcs, f"Missing {line}: {caller}")
            bound[caller] |= pcs
            for target in targets:
                bind(caller, target, line)
                if fixed:
                    self.fixed[caller].add(target)

        # RustEpubResources.cpp, ReaderOptionAccess: save and release are words 11 and 12.
        table, = {int(ref, 16) - 4 * word for caller, word in ((ROWS, 11), (DIALOG_DROP, 12))
                  for ref, offset in re.findall(r"# (\w+) <XP_EPUB_OPTIONS\+0x(\w+)>", blocks[caller])
                  if int(offset, 16) == 4 * word}
        by_address = defaultdict(list)
        for n, row in functions.items():
            by_address[int(row["address"], 16)].append(n)
        words = _elf_words(elf, table, 13)
        require(words, "Unreadable option access table")
        save, release = (min(by_address[word]) for word in words[11:13])
        require("SavedOptionDialog::capture(" in "".join(self.callees(blocks[save]))
                and "SavedOptionDialog*" in release, f"Changed saved dialog: {save}, {release}")

        publication, page = "publication.rs:", "option_popup/page.rs:"
        call(ROWS, CAPTURES | NOTICE, publication + "172", False)
        call(ROWS, {save}, page + "82")
        call(WRAP, {PAGE["prepare"]}, publication + "65")
        call(WRAP, {PAGE["release"]}, publication + "88")
        call(DIALOG_DROP, {release}, page + "54")
        call(DIALOG_DROP, {PAGE["release"]}, publication + "88")
        call(DIALOG["releasePixels"], {PAGE["releasePixels"]}, publication + "69")
        for caller in (WRAP, DIALOG["planBytes"]):
            call(caller, (), publication + "73")  # TABLES: a page has no plan size.
        call(COPY, {PAGE["band"], DIALOG["band"]}, publication + "76", False)
        call(ROOT, (), publication + "210", False)  # The visitor.
        call(ROOT, {PAGE["release"], DIALOG["release"]}, publication + "88", False)
        call(PHYSICAL + "source", {leaf["display_source"]}, "render_physical.rs:48")
        self.check_calls(traces, bound)

        operation, query = leaf["render_physical_operation"], leaf["render_physical_query"]
        rows = f"<{REDRAW}Rows>::prepare"
        for caller in (rows, f"<{BANDS}definition_bands::Header>::freeze_title",
                       f"<{BANDS}definition_bands::Header>::raster_sample"):
            # Only with_band (children/lookup_bands.rs:131-146) asks here, for a strip.
            require(all(loc[1].endswith(("lookup_bands.rs:142", "lookup_bands.rs:144")) for _, _, loc in traces[caller]
                        if loc[0].endswith("render_physical.rs:40")), f"Review the physical requests of {caller}")
            bind(caller, operation, "render_physical.rs:40")
            self.fixed[caller].add(operation)
        self.fixed[operation] = {one("GfxRenderer::beginStripTarget("), one("GfxRenderer::endStripTarget(")}
        self.operation = operation
        bind(PRESENT, query, "render_physical.rs:37")
        # A notice paints one message. The other pages paint only lines here.
        self.draw = one(f"<{REDRAW}LookupNotice>::paint::draw")
        record = "xp_ffi::app::epub::children::selection_scene::record"
        self.resource = record + "::resource"
        require(self.resource in functions and references(functions, blocks, self.draw)
                == {f"<{REDRAW}LookupNotice>::paint"}, "Changed notice painter")
        raster = "<xp_ui::ffi::Raster as xp_ui::draw::Sink>::paint"
        require(any(loc[0].endswith("ffi.rs:138") for _, _, loc in traces[raster]), "Missing notice raster")
        self.fixed.update({raster: {self.draw}, self.resource: {self.draw}})

    @staticmethod
    def callees(body):
        return re.findall(r"<([^<>]+(?:<[^<>]*>[^<>]*)*)>$", body, re.M)

    @staticmethod
    def check_calls(traces, bound):
        """Reject a stored call in the owners that no line above resolves."""
        owners = {ROOT, LOOKUP, PAINT, FEED, ROWS, COPY, WRAP, DIALOG_DROP, *PREPARE,
                  PHYSICAL + "source", *DETACHED}
        for caller in sorted(owners):
            missing = {pc for pc, _, _ in traces.get(caller, ())} - bound.get(caller, set())
            require(not missing, f"Unbound call in the dictionary pages: {caller} {sorted(missing)}")

    def outgoing(self, n, children, group, visitor, root, sites):
        """Return the callees of n while a dictionary page is the stored source."""
        children = set(children) | self.fixed.get(n, set())
        if n == self.operation:
            return self.fixed[n]
        inner = group in ("DictionaryPage", "OptionPage")
        if n == "xp_ui_plan_scene":
            return {self.resource}
        if n == ROWS:
            children |= set(NOTICE if group == "Lookup" else CAPTURES)
            # publication.rs submit() accepts only the owner of a selection or
            # of a definition (option_popup.rs, selection.rs). A notice is neither.
            return children - {WRAP, DIALOG_DROP} if group == "Lookup" else children
        if root in (ROOT, LOOKUP) and n in PREPARE:
            # rows() passes the first page. Only a later sleep picture refills
            # the font or turns the screen (dictionary_redraw.rs rows_prepare).
            return {f"<{REDRAW}Rows>::prepare"}
        if group == "Lookup" and n == f"<{REDRAW}Rows>::prepare":
            # Only a definition has a title (dictionary_redraw.rs Rows::prepare).
            return {c for c in children if "definition_bands::Header>::" not in c}
        if n == COPY:
            return children | {PAGE["band"]} | (set() if inner or group == "Lookup" else {DIALOG["band"]})
        if n == ROOT:
            # A live visit returns before the adoption, and never without a visitor.
            children |= {PAGE["release"]} | (set() if group == "Lookup" else {DIALOG["release"]})
            if visitor:
                children.add(self.labels.visit if group == "Lookup" else visitor)
            return children
        if n in self.fixed or n in DETACHED or n in (PAINT, FEED, LOOKUP):
            return children
        if group == "Lookup":
            return self.labels.outgoing(n, children, visitor, root, sites)
        if visitor and n == visitor:
            children.discard(self.labels.list_action)  # publication.rs lends rows without a popup.
        for site in sites:
            if site["kind"] == reader.PAINT:
                children.add(PAINT)
            elif site["kind"] == "release":
                children.update((PAGE["release"], DIALOG["release"]))
        return children
