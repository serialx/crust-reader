"""X3 continuations of the EPUB page and the action labels above it.

app/epub/render.rs stores one root for the open reader. It lends the page
of app/epub/render/pages.rs and paints the committed action labels over it
(app/epub/render/actions.rs). Charge that whole chain wherever a stored
replay is called. Paths are relative to rust/crates/xp-ffi/src/app unless
qualified.
"""

from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re

from graph_inventory import reachable
from linked import _elf_words, require

ANON = "(anonymous namespace)::"
ROOT = "xp_epub_reader_replay"
ACTION = "xp_ffi::app::epub::render::actions::"
PAGE = "ReaderAction.page"
OPTION_VISIT = "xp_option_visit"  # option_popup/rows.rs: submit.
POPUP = "PresentationRows.popup"
REPLAY = "PresentationSource.replay"
PAINT = "PresentationRows.paint"
GROUPS = ("EpubPage", "EpubOnce", "EpubShared", "EpubRepeat",
          "ReaderAction", "ReaderActionOnce", "ReaderActionRepeat")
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
DETACHED = OUTER | INNER
# Only a repeatable capture installs these. Each ONCE owns the others.
REPEATABLE = DETACHED - set(TABLES["ONCE"]) - set(LABELS["ONCE"])
# The label operations a stored table can call through DetachedRows.
OPERATIONS = {"band": "xp_reader_action_band", "release": "xp_reader_action_release",
              "prepare": "xp_reader_action_prepare", "releasePixels": "xp_reader_action_release_pixels"}

IDENTITY = "HalFile::sourceIdentity()"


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
    require(len(lines) == len(set(lines)) == 15, "Incomplete EPUB page dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review EPUB page replay: {path}")


def check_slots(slots):
    actual = {slot: name for group in slots.values() for slot, name in group.items()
              if slot.partition(".")[0] in GROUPS}
    require(actual == SLOTS, f"Review EPUB page bindings: {actual}")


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
    require(set(writers) == {"xp_ffi::app::epub::render::pages::publish", "xp_epub_page_actions", ROOT}
            and "GfxRenderer::publishPresentation" in blocks["xp_native_reader_source"],
            f"Missing EPUB page root writer: {sorted(writers)}")
    evidence["root"] = writers
    return evidence


def published(direct, blocks, roots):
    """Return the one arm of xp_native_reader_source that a label update takes.

    actions.rs publish() passes the constant operation 1, and
    RustEpubResources.cpp:983-987 only stores the root for it. The other
    arms belong to the toolbar, XTC, dictionary and viewer sources.
    """
    source, publish = "xp_native_reader_source", ACTION + "publish"
    below = reachable({**direct, source: set()}, roots)
    callers = {n for n in below if source in direct.get(n, ())}
    require(callers == {publish}, f"Review the reader source operations below a page: {sorted(callers)}")
    calls = re.findall(r"^.*\bjalr\b.*$", blocks[publish], re.M)
    require(len(calls) == 1 and f"<{source}>" in calls[0]
            and re.findall(r"\bli\s+a1,(\w+)", blocks[publish]) == ["1"], "Changed reader root publication")
    store, = (n for n in direct[source] if n.startswith("GfxRenderer::publishPresentation("))
    return {store}


class Reader:
    """Bind the labels around one page. Other groups keep their own edges."""

    def __init__(self, functions, blocks, elf, one, bind, direct, traces, refresh, work):
        self.evidence = tables(functions, blocks, elf)
        method = lambda owner, name: one(f"<{ACTION}{owner}>::{name}")
        self.detach = ACTION + "detach"
        self.visit, self.paint, self.feed = "xp_reader_action_visit", "xp_reader_action_paint", "xp_reader_action_feed"
        self.request = "xp_reader_action_popup"
        self.popup = method("Live", "popup")
        self.strip = method("Page", "paint")
        self.prepare = method("Detached", "prepare")
        self.reset = method("DetachedRows", "reset")
        self.new, self.install = method("Storage", "new"), method("Frame", "install")
        self.release_pixels = "xp_reader_action_release_pixels"
        self.list_action = one("ListBandPresentation::deliver(", "::_FUN(void*, PopupRequest const&)")
        self.raster = one("ListBandPresentation::paintRows(")
        self.capture = one(ANON + "EpubPageRows::capture(")
        require({self.detach, "xp_epub_page_actions"} <= direct[ROOT] and self.prepare in direct[self.detach]
                and self.popup in direct[self.request], "Changed reader action labels")

        leaf = {r["field"]: r["function"] for r in
                json.loads((work / "linked-epub-leaves.json").read_text())["leaves"] if "function" in r}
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

        call(self.capture, ROOT, "RustEpubResources.cpp:573")
        for line in ("694", "703"):  # A live visit, then a page without labels.
            call(ROOT, "xp_epub_page_replay", actions + line)
        call(self.detach, "xp_epub_page_replay", actions + "724")
        call(self.popup, refresh, actions + "592")
        call(self.popup, min(flash), actions + "595")
        call(self.popup, remember, actions + "596")
        call(frame, source, physical + "48")
        call(self.install, source, physical + "48")
        for caller in (self.install, self.feed, self.new):
            call(caller, query, physical + "37")
        call(label_facts, facts, actions + "286")
        for line in ("643", "651"):
            call(self.prepare, turn, actions + line)
        # The page depends on the visit, so outgoing() selects these targets.
        call(self.visit, self.paint, actions + "751", False)
        call(self.paint, "xp_epub_page_paint", actions + "152")
        call(self.strip, "xp_epub_page_paint", actions + "152", False)
        call(self.strip, "xp_epub_rows_band", actions + "157", False)
        call(self.prepare, "xp_epub_repeat_prepare", actions + "114", False)
        # Both page tables that a label can cover have no plan size (tables()).
        require(all(names[4:] in ((), (None, None)) for names in TABLES.values()), "Unknown page plan size")
        call(self.prepare, "xp_reader_action_bytes", actions + "123", False)
        call(self.release_pixels, "xp_epub_repeat_release_pixels", actions + "127", False)
        call(self.reset, "xp_epub_repeat_release", actions + "132", False)
        self.check_calls(traces, bound)

        self.published = published(direct, blocks, set(SLOTS.values()) | {self.visit, remember})
        self.prepares = {"xp_epub_rows_prepare", "xp_epub_repeat_prepare", OPERATIONS["prepare"]}
        self.detached = DETACHED

    @staticmethod
    def check_calls(traces, bound):
        """Reject a stored call in the labels that no line above resolves."""
        for caller, calls in traces.items():
            if caller == ROOT or ACTION in caller or caller.startswith("xp_reader_action_"):
                missing = {pc for pc, _, _ in calls} - bound[caller]
                require(not missing, f"Unbound call in the reader action labels: {caller} {sorted(missing)}")

    @staticmethod
    def shows_popup(visitor):
        return visitor == OPTION_VISIT or visitor.startswith(ANON + "drawSourcePopup(")

    def outgoing(self, n, children, visitor, root, sites):
        """Return the callees of n while the EPUB page is the stored source."""
        children = set(children) | self.fixed.get(n, set())
        if n == "xp_native_reader_source":
            return self.published
        if n == ROOT:
            # actions.rs:681-698 returns from a live visit before the capture.
            return children - {self.detach} if visitor else children
        if n == "xp_epub_page_replay":
            # pages.rs calls the visitor or the detach helper, never both.
            return children | ({self.visit} if visitor else set())
        if n == self.visit:
            return children | {visitor}
        if n == self.request and visitor == OPTION_VISIT:
            return set()  # actions.rs:550 refuses every option dialog.
        if n == self.strip:
            # Only a capture without a visitor lends detached rows.
            live = visitor or root in (self.paint, self.request, self.feed)
            return children | ({"xp_epub_page_paint"} if live else {"xp_epub_rows_band", "xp_epub_repeat_band"})
        if n == self.prepare:
            # A new capture already holds its strip. Only a later sleep
            # picture prepares it again (pages.rs PageRows and Repeated).
            return children | ({"xp_epub_rows_prepare", "xp_epub_repeat_prepare"}
                               if root == OPERATIONS["prepare"] else set())
        if n == self.reset:
            return children | {"xp_epub_rows_release", "xp_epub_repeat_release"}
        if n == self.release_pixels:
            return children | {"xp_epub_rows_release_pixels", "xp_epub_repeat_release_pixels"}
        # The native list frame has no part in these labels.
        require(n != self.raster, f"Unresolved list raster in the EPUB page under {visitor or root}")
        if visitor and n == visitor:
            children.discard(self.list_action)
            if self.shows_popup(visitor):
                children.add(self.request)
        for site in sites:
            if site["kind"] == PAINT:
                children.add(self.paint)
            elif site["kind"] == "release":
                children.update(("xp_epub_rows_release", "xp_epub_repeat_release"))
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
    if target == ROOT:
        for name in chain:
            if name.startswith(REPLACED):
                return "epub-replaced"
            # The entry loads the book before the first page can publish
            # (epub/base.rs:100-125, epub/lifetime.rs:22-60).
            if name == "<xp_ffi::app::epub::EpubSession>::load_book":
                return "epub-before-page"
        return None
    if target in DETACHED:
        if chain[-1].startswith(ANON + "DialogRows::prepare("):
            return "dictionary-page"  # DictionaryPresentation.cpp:37-53.
        if target in REPEATABLE:
            # Only SleepRows.cpp:12 requests a repeatable capture. See the
            # same rule for the Details cover in replay_owners.py.
            if any(n.startswith("SerialScreenshotState writeSerialScreenshot") for n in chain):
                return "single-screenshot"
            if any(n.startswith("presentTransientPopup(") for n in chain):
                return "single-popup"
    return None
