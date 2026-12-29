"""X3 continuations of a reader page and the action labels above it.

app/epub/render.rs stores one root for the open EPUB reader. It lends the
page of app/epub/render/pages.rs and paints the committed action labels over
it (app/epub/render/actions.rs). The XTC reader and the lookup notice store
their own roots over the same labels (xtc_page.py, replay_dictionary.py). Charge that whole chain wherever a stored replay
is called. Paths are relative to rust/crates/xp-ffi/src/app unless
qualified.
"""

from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re

from graph_inventory import reachable
from linked import _elf_words, require
import popup_layer as popups
import toolbar_replay as toolbar
import viewer_page
import xtc_page as xtc

ANON = "(anonymous namespace)::"
ROOT = "xp_epub_reader_replay"
ACTION = "xp_ffi::app::epub::render::actions::"
BODY = ACTION + "replay"  # Every root with labels ends here.
NOTICE = "xp_dictionary_lookup_replay"
PAGE = "ReaderAction.page"
POPUP = "PresentationRows.popup"
REPLAY = "PresentationSource.replay"
PAINT = "PresentationRows.paint"
GROUPS = ("EpubPage", "EpubOnce", "EpubShared", "EpubRepeat",
          "ReaderAction", "ReaderActionOnce", "ReaderActionRepeat", xtc.GROUP)
SLOTS = {
    "EpubPage.PresentationSource.replay": ROOT,
    "EpubPage.ReaderAction.page": "xp_epub_page_replay",
    "EpubPage.PresentationRows.paint": "xp_epub_page_paint",
    "EpubOnce.DetachedRows.band": "xp_epub_rows_band",
    "EpubOnce.DetachedRows.release": "xp_epub_rows_release",
    "EpubShared.DetachedRows.band": "xp_epub_rows_band",
    "EpubShared.DetachedRows.release": "xp_epub_rows_release",
    "EpubShared.DetachedRows.prepare": "xp_epub_rows_prepare",
    "EpubShared.DetachedRows.releasePixels": "xp_epub_rows_release_pixels",
    "EpubRepeat.DetachedRows.band": "xp_epub_repeat_band",
    "EpubRepeat.DetachedRows.release": "xp_epub_repeat_release",
    "EpubRepeat.DetachedRows.prepare": "xp_epub_repeat_prepare",
    "EpubRepeat.DetachedRows.releasePixels": "xp_epub_repeat_release_pixels",
    "ReaderAction.PresentationRows.paint": "xp_reader_action_paint",
    "ReaderAction.PresentationRows.popup": "xp_reader_action_popup",
    "ReaderAction.DisplaySource.paint": "xp_reader_action_feed",
    "ReaderActionOnce.DetachedRows.band": "xp_reader_action_band",
    "ReaderActionOnce.DetachedRows.release": "xp_reader_action_release",
    "ReaderActionOnce.DetachedRows.planBytes": "xp_reader_action_bytes",
    "ReaderActionRepeat.DetachedRows.band": "xp_reader_action_band",
    "ReaderActionRepeat.DetachedRows.release": "xp_reader_action_release",
    "ReaderActionRepeat.DetachedRows.prepare": "xp_reader_action_prepare",
    "ReaderActionRepeat.DetachedRows.releasePixels": "xp_reader_action_release_pixels",
    "ReaderActionRepeat.DetachedRows.planBytes": "xp_reader_action_bytes",
    **xtc.SLOTS,
}
TABLES = {
    "ONCE": ("xp_epub_rows_band", "xp_epub_rows_release", None, None),
    "SHARED": ("xp_epub_rows_band", "xp_epub_rows_release", "xp_epub_rows_prepare", "xp_epub_rows_release_pixels"),
    "REPEATED": ("xp_epub_repeat_band", "xp_epub_repeat_release", "xp_epub_repeat_prepare",
                 "xp_epub_repeat_release_pixels"),
}
# The label tables: band, release, prepare, releasePixels, redrawScratch, planBytes.
LABELS = {
    "ONCE": ("xp_reader_action_band", "xp_reader_action_release", None, None, None, "xp_reader_action_bytes"),
    "REPEATED": ("xp_reader_action_band", "xp_reader_action_release", "xp_reader_action_prepare",
                 "xp_reader_action_release_pixels", None, "xp_reader_action_bytes"),
}
OUTER = {name for names in LABELS.values() for name in names if name}
INNER = {name for names in TABLES.values() for name in names if name}
DETACHED = OUTER | INNER | set(xtc.OPERATIONS.values())
# Only a repeatable capture installs these. Each ONCE owns the others.
# The XTC page has one table for both.
REPEATABLE = (OUTER | INNER) - set(TABLES["ONCE"]) - set(LABELS["ONCE"])
# The label operations a stored table can call through DetachedRows.
OPERATIONS = {"band": "xp_reader_action_band", "release": "xp_reader_action_release",
              "prepare": "xp_reader_action_prepare", "releasePixels": "xp_reader_action_release_pixels"}

# Every stored operation of a captured EPUB page. The percent dialog, the one user, copies
# only that page (epub/children/percent.rs: percent_page), never an XTC page.
ROWS = defaultdict(set)
for _slot, _name in SLOTS.items():
    if ".DetachedRows." in _slot and _slot not in xtc.SLOTS:
        ROWS[_slot.rpartition(".")[2]].add(_name)
ROW_SLOTS = {name: slot for slot, name in SLOTS.items() if ".DetachedRows." in slot and slot not in xtc.SLOTS}

IDENTITY = "HalFile::sourceIdentity()"


# The page of each stored root, and the rows it lends or gives away.
EPUB_ROOTS = {ROOT, "xp_epub_page_replay", "xp_epub_page_paint"} | INNER
EPUB_ROWS = dict(page={"xp_epub_page_replay"}, paint={"xp_epub_page_paint"}, first=set(),
                 band={"xp_epub_rows_band", "xp_epub_repeat_band"},
                 prepare={"xp_epub_rows_prepare", "xp_epub_repeat_prepare"},
                 release={"xp_epub_rows_release", "xp_epub_repeat_release"},
                 releasePixels={"xp_epub_rows_release_pixels", "xp_epub_repeat_release_pixels"})
XTC_ROWS = dict(page={xtc.PAGE + "replay"}, paint=xtc.PAINT, first={xtc.OPERATIONS["prepare"], "xp_list_frozen_bytes"}, band=xtc.BAND,
                prepare={xtc.OPERATIONS["prepare"], "xp_list_frozen_bytes"}, release=xtc.RELEASE,
                releasePixels={xtc.OPERATIONS["releasePixels"]})
# The lookup notice: its page always owns a strip (replay_dictionary.py).
NOTICE_ROWS = dict(page={"xp_dictionary_replay"}, paint={"xp_dictionary_paint"}, first=set(),
                   band={"xp_dictionary_page_band"}, prepare={"xp_dictionary_page_prepare"},
                   release={"xp_dictionary_page_release"}, releasePixels={"xp_dictionary_page_release_pixels"})
PUBLISH = "xp_native_replay_publish"  # Stores a root in the renderer.
PAGES = ("xp_epub_page_replay", xtc.PAGE + "replay", "xp_dictionary_replay", viewer_page.BARE)


def identity_tail(direct, physical, frames):
    """Bound a font file's identity by its qualified modification-time read.

    HalStorage.cpp takes the same lock and date for both. The identity adds
    the cached size and the ROM crc32_le, a frameless leaf.
    """
    date = "HalFile::modificationTime()"
    require(direct[IDENTITY] - direct[date] == {"FsBaseFile::fileSize() const"}
            and not direct["FsBaseFile::fileSize() const"] and frames["FsBaseFile::fileSize() const"] <= 16,
            f"Changed font identity read: {direct[IDENTITY] - direct[date]}")
    return physical["roots"][date]["returning"]["bytes"] - frames[date]


def check_sources(root=Path(__file__).resolve().parents[2]):
    """Pin the page owner, its action labels, exits and capture requests."""
    lines = Path(__file__).with_name("reader-replay.sha256").read_text().splitlines()
    require(len(lines) == len(set(lines)) == 14, "Incomplete EPUB page dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review EPUB page replay: {path}")


def check_slots(slots):
    actual = {slot: name for group in slots.values() for slot, name in group.items()
              if slot.partition(".")[0] in GROUPS}
    require(actual == SLOTS, f"Review EPUB page bindings: {actual}")


def leaves(work):
    """The functions behind the resource table that ActivityManager.cpp installs."""
    return {r["field"]: r["function"] for r in
            json.loads((work / "linked-epub-leaves.json").read_text())["leaves"] if "function" in r}


def tables(functions, blocks, elf):
    """Read the three page tables and the two label tables from the image."""
    address = lambda name: int(functions[name]["address"], 16) if name else 0
    evidence = {}
    for module, group, prefix in (("xp_ffi::app::epub::render::pages::", TABLES, ""), (ACTION, LABELS, "label ")):
        for table, names in group.items():
            refs = {ref for ref in re.findall(r"# (\w+) <" + module + table + ">", blocks[module + "detach"])}
            require(len(refs) == 1, f"Missing EPUB page table {prefix}{table}")
            ref, = refs
            words = _elf_words(elf, int(ref, 16), 7)
            expected = [address(n) for n in names] + [0] * (6 - len(names))
            require(words and words[:6] == expected and words[6] & 255 == 0,
                    f"Changed EPUB page table {prefix}{table}")
            evidence[prefix + table] = dict(address=ref, words=words)

    def references(name):
        ref = f'# {functions[name]["address"]} <{name}>'
        return {n: [line for line in body.splitlines() if ref in line] for n, body in blocks.items() if ref in body}

    pointers = references("xp_epub_page_replay")
    require(set(pointers) == {"xp_epub_page_actions"}, f"Missing EPUB page callback in the committed receipt: {pointers}")
    evidence["xp_epub_page_replay"] = pointers
    # pages.rs publishes the root. The root hands itself to the label update,
    # and the toolbar asks xp_epub_page_actions for it.
    writers = references(ROOT)
    publish = "xp_ffi::app::epub::render::pages::publish"
    require(set(writers) == {publish, "xp_epub_page_actions", ROOT}
            and all(f"<{PUBLISH}>" in blocks[n] for n in (publish, f"<{ACTION}Live>::popup")),
            f"Missing EPUB page root writer: {sorted(writers)}")
    evidence["root"] = writers
    return evidence


class Reader:
    """Bind the labels around one page. Other groups keep their own edges."""

    def __init__(self, functions, blocks, elf, one, bind, direct, traces, refresh, work, *, gh_release=False):
        self.evidence = tables(functions, blocks, elf)
        method = lambda owner, name: one(f"<{ACTION}{owner}>::{name}")
        self.detach = ACTION + "detach"
        self.visit, self.paint, self.feed = "xp_reader_action_visit", "xp_reader_action_paint", "xp_reader_action_feed"
        self.request = "xp_reader_action_popup"
        self.popup = method("Live", "popup")
        self.strip = method("Page", "paint")
        self.prepare = method("Detached", "prepare")
        # The compiler keeps one copy of this body for the labels and the popup layer.
        self.reset = popups.RESET
        self.strip_ready = method("DetachedRows", "prepare")
        self.new, self.install = method("Storage", "new"), method("Frame", "install")
        self.release_pixels = "xp_reader_action_release_pixels"
        if "xp_viewer_paint" in functions:
            self.list_action = "xp_viewer_popup"
            self.raster = viewer_page.FRAME_BODY + "paint"
        else:
            self.list_action = one("ListBandPresentation::popup(")
            self.raster = one("ListBandPresentation::paintRows(")
        capture = one("xp_ffi::app::startup::replay::dialog::capture_parent")
        require({BODY, "xp_epub_page_actions"} <= direct[ROOT] and BODY in direct[xtc.ROOT]
                and direct[NOTICE] == {BODY} and BODY in direct[viewer_page.ROOT]
                and self.detach in direct[BODY] and self.prepare in direct[self.detach]
                and self.popup in direct[self.request] and self.strip_ready in direct[self.prepare], "Changed reader action labels")

        leaf = leaves(work)
        query, source, turn = leaf["render_physical_query"], leaf["display_source"], leaf["render_orientation"]
        flash = {n for n in functions if re.fullmatch(
            r"XP_APP_TEXT_FACTS::\{lambda\(unsigned char const\*\)#\d\}::_FUN\(unsigned char const\*?\)", n)}
        require(flash and len({functions[n]["address"] for n in flash}) == 1, f"Changed flash label test: {flash}")
        frame = one("core::ptr::drop_glue::<alloc::boxed::Box<" + ACTION + "Storage>>")
        label_facts = one(ACTION + "facts")
        remember = one("xp_ffi::app::epub::render::replay::remember_actions")
        facts = one("rustAppResources(", "{lambda(XpAppPopupFacts*)#1}::_FUN(XpAppPopupFacts*)")
        physical, actions = "epub/render_physical.rs:", "render/actions.rs:"
        # Calls with one possible target. The others depend on the borrowed page.
        self.fixed = defaultdict(set)
        bound = defaultdict(set)

        def call(caller, target, line, fixed=True):
            pcs = {pc for pc, _, loc in traces[caller] if any(l.split(" ")[0].endswith(line) for l in loc)}
            require(pcs and target in functions, f"Missing {line}: {caller} -> {target}")
            bind(caller, target, line)
            bound[caller] |= pcs
            if fixed:
                self.fixed[caller].add(target)

        call(capture, ROOT, "epub/children/percent.rs:480", False)
        # The page and its rows depend on the stored root, so outgoing() selects these targets.
        for page in PAGES:
            for line in ("717", "726"):  # A live visit, then a page without labels.
                call(BODY, page, actions + line, False)
            call(self.detach, page, actions + "748", False)
        call(self.popup, refresh, actions + "616")
        call(self.popup, min(flash), actions + "619")
        # The frame below an error page of the viewer. Its copy is a native Frozen.
        self.native = viewer_page.native(one, functions)
        other = viewer_page.rows(self.native)
        for target in (remember, xtc.ROWS + "remember", viewer_page.REMEMBER,
                       "xp_ffi::app::epub::children::lookup_bands::publication::" + NOTICE + "::remember"):
            call(self.popup, target, actions + "620")
        call(frame, source, physical + "48")
        call(self.install, source, physical + "48")
        for caller in (self.install, self.feed, self.new):
            call(caller, query, physical + "37")
        call(label_facts, facts, actions + "310")
        for line in ("666", "674"):
            call(self.prepare, turn, actions + line)
        call(self.visit, self.paint, actions + "771", False)
        for target in ("xp_epub_page_paint", *sorted(xtc.PAINT | NOTICE_ROWS["paint"] | other["paint"])):
            call(self.paint, target, actions + "179", False)
            call(self.strip, target, actions + "179", False)
        for target in ("xp_epub_rows_band", *sorted(xtc.BAND | NOTICE_ROWS["band"] | other["band"])):
            call(self.strip, target, actions + "126", False)
        for target in ("xp_epub_repeat_prepare", xtc.OPERATIONS["prepare"], *NOTICE_ROWS["prepare"]):
            call(self.strip_ready, target, actions + "141", False)
        # The page tables that a label can cover have no plan size (tables(),
        # xtc_page.py, replay_dictionary.py). Only the list of an error page (XTC or viewer) has one.
        require(all(names[4:] in ((), (None, None)) for names in TABLES.values()), "Unknown page plan size")
        for target in ("xp_reader_action_bytes", "xp_list_frozen_bytes", self.native.bytes):
            call(self.prepare, target, actions + "150", False)
        for target in ("xp_epub_repeat_release_pixels", xtc.OPERATIONS["releasePixels"], *NOTICE_ROWS["releasePixels"]):
            call(self.release_pixels, target, actions + "154", False)
        for target in ("xp_epub_repeat_release", *sorted(xtc.RELEASE | NOTICE_ROWS["release"] | other["release"])):
            call(self.reset, target, popups.RESET_LINE, False)
        if gh_release:
            # actions.rs:535 and :624 inline log::message, including its
            # enabled check (RustEpubResources.cpp:1202, slot 47).
            slot, = [r for r in json.loads((work / "linked-epub-leaves.json").read_text())["leaves"]
                     if r["field"] == "log_enabled"]
            require(slot["index"] == 47 and slot["fixed_frame"] == 0, "Changed log_enabled slot")
            formatted = "xp_ffi::app::epub::book_owner::log::formatted"
            for owner, severity, frame in [(method("Frame", "record"), 1, 112), (self.popup, 2, 64)]:
                site, = re.findall(r"lw\s+a1,188\(\w+\)\n(?:[^\n]*\n){0,5}[^\n]*li\s+a0,"
                                   + str(severity) + r"\n(\w+):[^\n]*jalr\s+a1\n[^\n]*beqz\s+a0,", blocks[owner])
                require(site in {pc for pc, _, _ in traces[owner]} and functions[owner]["frame"] == frame
                        and formatted in direct[owner], "Changed inline reader logging")
                bound[owner].add(site)
                self.fixed[owner].add(slot["function"])
                self.evidence[owner] = dict(enabled=slot, pc=site, severity=severity)
        self.check_calls(traces, bound)
        self.xtc = xtc.Routes(direct, functions, traces, blocks, one, bind)
        self.evidence["Xtc"] = xtc.evidence(functions, blocks, elf)
        self.evidence["Viewer"] = viewer_page.evidence(functions, blocks, elf, work / "symbols.txt")
        for caller, targets in self.xtc.edges.items():
            self.fixed[caller] |= targets

        self.prepares = {"xp_epub_rows_prepare", "xp_epub_repeat_prepare", OPERATIONS["prepare"]}
        self.detached = DETACHED | set(toolbar.OPERATIONS.values())

    @staticmethod
    def check_calls(traces, bound):
        """Reject a stored call in the labels that no line above resolves."""
        for caller, calls in traces.items():
            if caller in (ROOT, xtc.ROOT, NOTICE, viewer_page.ROOT) or ACTION in caller or caller.startswith("xp_reader_action_"):
                missing = {pc for pc, _, _ in calls} - bound[caller]
                require(not missing, f"Unbound call in the reader action labels: {caller} {sorted(missing)}")

    @staticmethod
    def shows_popup(visitor):
        return visitor == popups.POPUP_VISIT

    def epub(self, root):
        """Whether only an EPUB page can be behind this root.

        The capture below a percent dialog starts the EPUB root itself (bound
        above: epub/children/percent.rs), and only an EpubSession opens that
        dialog (epub/children/launch.rs: launch_owned_percent).
        """
        return root in EPUB_ROOTS

    def rows(self, root, arm=None):
        """The page behind a stored root. The label tables can hold any page."""
        other = viewer_page.rows(self.native, arm)
        if root == viewer_page.ROOT:
            return other
        if self.epub(root):
            return EPUB_ROWS
        if root in xtc.SLOTS.values():
            return XTC_ROWS
        if root == NOTICE:
            return NOTICE_ROWS
        return {name: EPUB_ROWS[name] | XTC_ROWS[name] | NOTICE_ROWS[name] | other[name] for name in EPUB_ROWS}

    def outgoing(self, n, children, visitor, root, sites, arm=None):
        """Return the callees of n while a page with labels is the stored source."""
        children = set(children) | self.fixed.get(n, set())
        rows = self.rows(root, arm)
        if n == BODY:
            # actions.rs:704-721 returns from a live visit before the capture.
            return (children - {self.detach} if visitor else children) | rows["page"]
        if n == self.detach:
            return children | rows["page"]
        if n == "xp_epub_page_replay":
            # pages.rs calls the visitor or the detach helper, never both.
            return children | ({self.visit} if visitor else set())
        if root not in (NOTICE, viewer_page.ROOT) and not self.epub(root):
            children = self.xtc.outgoing(n, children, self.visit if visitor else None)
        if n == self.visit:
            return children | {visitor}
        if n == self.paint:
            return children | rows["paint"]
        if n == self.strip:
            # Only a capture without a visitor lends detached rows.
            live = visitor or root in (self.paint, self.request, self.feed)
            return children | rows["paint" if live else "band"]
        if n == self.strip_ready:
            # A new EPUB capture already holds its strip. Only a later sleep
            # picture prepares it again (pages.rs PageRows and Repeated).
            # A new XTC capture opens the file here.
            return children | (rows["prepare"] if root == OPERATIONS["prepare"] else rows["first"])
        if n == self.reset:
            return children | rows["release"]
        if n == self.release_pixels:
            return children | rows["releasePixels"]
        # Only the error page of the viewer is a native list frame below the labels.
        # Its copy replays plans, never the raster (ListBandPresentation.cpp: Frozen::band).
        require(n != self.raster or root == viewer_page.ROOT and arm == viewer_page.ERROR or root in (self.paint, self.request, self.feed), f"Unresolved list raster in the EPUB page under {visitor or root}")
        if visitor and n == visitor:
            children.discard(self.list_action)
            if self.shows_popup(visitor):
                children.add(self.request)
        for site in sites:
            if site["kind"] == PAINT:
                children.add(self.paint)
            elif site["kind"] == "release":
                children |= rows["release"]
        return children


# Reader launches and every other top-level screen use App::replace, which
# exits the current screen and all parents before the next one enters
# (mod.rs:586-718,739-788 and xp-ui/src/app/mod.rs:161-179,224-250).
# EpubSession::exit closes the page registry and the renderer root
# (epub/base.rs:219-236, epub/render/pages.rs close). So none of these
# owners can run while the renderer still names an EPUB page. Only the
# reader's children, its own Wi-Fi loan, the global panel and sleep can.
REPLACED = (
    "<xp_ffi::app::home::Home>::",
    "<xp_ffi::app::home_books::Collection>::",
    "<xp_ffi::app::transfer::Transfer",
    "<xp_ffi::app::library_list::session::Screen",
    "<xp_ffi::app::files::device::Screen",
    "<xp_ffi::app::viewer::device::Screen",
    "<xp_ffi::app::catalog::",
    "<xp_ffi::app::settings::section::",
    "<xp_ffi::app::ko_settings::Editor",
    "<xp_ffi::app::updates::Screen",
    "<xp_ffi::app::epub::manual_sync::ManualSync",
    "<xp_ffi::app::startup::",
)


def exclusion(chain, target):
    # toolbar_view.rs forgets both toolbar receipts when the session drops its toolbar.
    if target in (ROOT, *toolbar.ROOTS):
        for name in chain:
            if name.startswith(REPLACED):
                return "epub-replaced"
            # The entry loads the book before the first page can publish
            # (epub/base.rs:100-125, epub/lifetime.rs:22-60).
            if name == "<xp_ffi::app::epub::EpubSession>::load_book":
                return "epub-before-page"
        return None
    if target in DETACHED or target in toolbar.OPERATIONS.values():
        if target in REPEATABLE | toolbar.REPEATABLE:
            # Only SleepRows.cpp:12 requests a repeatable capture.
            if any(n.startswith("SerialScreenshotState writeSerialScreenshot") for n in chain):
                return "single-screenshot"
            if popups.transient(chain):
                return "single-popup"
    return None
