"""Stored replay of the XTC reader page on the linked X3 image.

The renderer keeps one root for the open page. The root wraps the page of
rust/crates/xp-ffi/src/app/epub/xtc/resident.rs with the action labels.
Without a visitor the page copies its operands, and a labelled copy opens
the file at once. Every callback below the root needs a linked call at its
source line. A missing or new one stops the audit.
"""

from collections import defaultdict
from hashlib import sha256
from pathlib import Path
import re

from graph_inventory import reachable
from linked import require
from replay_reader import PAINT

GROUP = "Xtc"
SLOT = GROUP + ".PresentationSource.replay"
PAGE = "xp_ffi::app::epub::xtc::page::resident::"
DETACHED = f"<{PAGE}Detached>::"
ACTION = "ReaderActionPresentation::"
ANON = "(anonymous namespace)::"
SERVICES = "xp_ffi::xtc_owner::services::"
PARSER = "xtc::RustXtcParser::{lambda"
SOURCE = "xp_native_reader_source"
# Modules that hold only code of this page and its file parser.
OWN = ("epub/xtc/resident.rs", "/xtc_owner/mod.rs", "/xtc_owner/text.rs", "/xtc_owner/chapters.rs",
       "/xtc_owner/resident.rs", "/book_io/xtc_reader.rs", "/bands/xtc_status.rs")


def check_sources(root=Path(__file__).resolve().parents[2]):
    """Pin the page owner, its parser, the status mask and the native root."""
    lines = Path(__file__).with_name("xtc-page.sha256").read_text().splitlines()
    require(len(lines) == len(set(lines)) == 14, "Incomplete XTC page dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review XTC page replay: {path}")


def native_root(functions, blocks):
    """The function that operation 11 of xp_native_reader_source publishes."""
    root, = (n for n in functions if n.startswith(ANON + "XtcSource::replay(") and "::{lambda" not in n)
    ref = f'# {functions[root]["address"]} <{root}>'
    writers = {n: [line for line in body.splitlines() if ref in line] for n, body in blocks.items() if ref in body}
    require(set(writers) == {SOURCE, root}, f"Review XTC page writers: {sorted(writers)}")
    return root, writers


class Routes:
    """Edges of the page, its parser services and the native labels."""

    def __init__(self, direct, frames, traces, one, bind):
        self.direct = direct
        self.edges = defaultdict(set)
        self.bound = defaultdict(set)
        self.root = one(ANON + "XtcSource::replay(")
        self.labels = one(ACTION + "replay(")
        self.page = PAGE + "replay"
        self.error = one("xtcError(")
        self.show = one("prepareXtcError(")
        self.pixels = one(ACTION + "Detached::pixels(")
        self.prepare = one(ACTION + "Active::prepareFrame(")
        self.popup = one(ACTION + "Active::popup(")
        self.visit = one(ACTION + "Active::visit(")
        rows, popup = "::_FUN(void*, unsigned char*, int, int)", "::_FUN(void*, PopupRequest const&)"
        glyphs = "::_FUN(void*, XpGlyphTarget const&)"
        self.paint, self.request = one(ACTION + "Active::visit(", rows), one(ACTION + "Active::visit(", popup)
        self.live, self.copied = one(ACTION + "Active::prepareFrame(", glyphs), one(ACTION + "Detached::pixels(", glyphs)
        self.lent = one(SOURCE + "::{lambda", rows)
        self.list = one("ListBandPresentation::deliver(")
        self.list_paint = one("ListBandPresentation::deliver(", rows)
        self.list_popup = one("ListBandPresentation::deliver(", popup)
        self.raster = one("ListBandPresentation::paintRows(")
        self.restore = "ListBandPresentation::restorePopups()"
        self.freeze = one(ANON + "drawPageError(", "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)")
        require({self.pixels} <= direct[self.labels] and {self.prepare} <= direct[self.popup] & direct[self.visit]
                and {self.list, self.show} <= direct[self.error] and PAGE + "error" in direct[self.page],
                "Changed XTC page labels or error page")

        def edge(caller, target, line):
            pcs = {pc for pc, _, loc in traces[caller] if any(l.split(" ")[0].endswith(line) for l in loc)}
            require(pcs and target in frames, f"Missing {line}: {caller} -> {target}")
            bind(caller, target, line)
            self.bound[caller] |= pcs
            self.edges[caller].add(target)

        native = "ReaderActionPresentation.cpp:"
        for line in ("151", "153", "157"):
            edge(self.labels, self.page, native + line)
        edge(self.popup, one(ANON + "refreshPopup("), native + "82")
        edge(self.popup, one(ANON + "XtcSource::replay(", "ReaderActionLabels const&)"), native + "84")
        for target in (self.live, self.copied, f"<{PAGE}Raster>::paint"):
            edge(self.raster, target, "ListBandPresentation.cpp:557")
        leaves = {n for n in frames if n.startswith(PARSER)}
        services = {n for n in frames if n.startswith(SERVICES)}
        require(len(leaves) == 9 and len(services) == 9, f"Review XTC parser services: {leaves | services}")
        storage = one("HomeBookStorage::xtcStorage(")
        identity = one(ANON + "identity(")
        resources = "rustAppResources(GfxRenderer&, MappedInputManager&)::"
        memory = {one(resources, "::_FUN(unsigned char, unsigned int)"),
                  one(resources, "::_FUN(unsigned char, unsigned char*)")}
        for caller, calls in traces.items():
            for pc, functions, lines in calls:
                inner = functions[0]
                if inner.startswith(("<xp_core::book_io::xtc_reader::Services>::", "xp_core::book_io::xtc_reader::")):
                    targets = services
                elif caller.startswith((SERVICES, "<xp_ffi::xtc_owner::", "xp_xtc_owner_")):
                    targets = leaves
                elif caller.startswith("<xp_ffi::app::home_books::Xtc"):
                    targets = {storage}
                elif caller == PAGE + "load":
                    targets = {identity}
                elif inner.startswith("<xp_ffi::app::resources::Buffer"):
                    targets = memory
                else:
                    continue
                self.edges[caller] |= targets
                self.bound[caller].add(pc)

    def check_calls(self, traces, blocks):
        """Reject a stored call of the page or its parser that no edge resolves."""
        graph = {n: self.direct.get(n, set()) | self.edges.get(n, set()) for n in {*self.direct, *self.edges}}
        # A stored replay always has a visitor or an output (PresentationSource.h).
        # Only a first show takes the refresh in error().
        graph[self.show] = set()
        graph[SOURCE] = self.raster_source(graph.get(SOURCE, ()))
        for caller in sorted(reachable(graph, {self.page, DETACHED + "prepare", DETACHED + "band"})):
            if caller == PAGE + "error":
                continue
            missing = {pc for pc, _, lines in traces.get(caller, ()) if any(p in lines[0] for p in OWN)}
            missing -= self.bound[caller]
            # An outlined sequence returns through t0.
            missing = {pc for pc in missing if not re.search(rf"^{pc}:.*\sjr\s+t0$", blocks[caller], re.M)}
            require(not missing, f"Unbound call in the XTC page: {caller} {sorted(missing)}")

    def raster_source(self, children):
        """page.rs reaches only operation 12, a lent raster, and 13, a detached copy."""
        return {n for n in children if n.startswith((
            "ListBandPresentation::prepareRaster(", "std::unique_ptr<ListBandPresentation", "DetachedRows::reset("))}

    def operations(self, one):
        """The stored tables of a copy: the Rust page, then the labels around it."""
        names = dict(prepare="prepare", band="band", release="release", releasePixels="release_pixels")
        page = {kind: DETACHED + name for kind, name in names.items()}
        # ReaderActionPresentation.cpp: once.release, once.planBytes, twice.releasePixels.
        drop, pixels = (one(self.labels.partition("(")[0] + "(", "{lambda(void*)#%d}::_FUN(void*)" % i) for i in (1, 3))
        require("DetachedRows::reset()" in self.direct[drop], "Changed XTC label release")
        return page, dict(prepare=self.pixels, band=one(ACTION + "Detached::band("), release=drop, releasePixels=pixels)

    def nested(self, tails):
        """Rows of the page itself. The labels read them from inside their own frame."""
        def inner(n):
            children = self.direct[n] | self.edges[n]
            if n == self.list_paint:
                children = children - {self.restore}  # drawPageError has no replay receipt.
            return children - {self.live, self.copied}
        return {n: tails(n, inner) for n in (self.lent, self.list_paint)}

    def outgoing(self, n, children, visitor, sites):
        """Return the callees of n while the XTC page is the stored source."""
        children = set(children) | self.edges.get(n, set())
        if n == self.labels:
            return children - {self.pixels} if visitor else children
        if n == SOURCE:
            return self.raster_source(children) | ({self.visit} if visitor else set())
        if n == self.visit:
            return children | {visitor}
        if n == self.error:
            return children - {self.show}  # Only a first show has no visitor and no output.
        if n == self.list:
            # The error page has no receipt, so no saved popup.
            children.discard(self.restore)
            if visitor:
                children = {c for c in children if not c.startswith("ListBandPresentation::releaseDetachedRows(")}
                children.add(self.visit)
            return children
        if n == self.raster:
            return children - {f"<{PAGE}Raster>::paint"}  # Only the inner frame of nested().
        if visitor and n == visitor and self.list_popup in children:
            children = children - {self.list_popup} | {self.request}
        for site in sites:
            if site["kind"] == PAINT:
                children |= {self.lent, self.list_paint} if n.startswith(ACTION) else {self.paint}
            elif site["mode"] == "detached" and (n.startswith(ACTION) or n == "DetachedRows::reset()"):
                name = dict(prepare="prepare", band="band", release="release", releasePixels="release_pixels").get(site["kind"])
                if name:  # The page has no plan size.
                    children.add(DETACHED + name)
        return children


def budgets(report, limits):
    """The deepest route per task and stored slot, and those above a limit."""
    names = {name: slot for table in report["slots"].values() for slot, name in table.items()}
    lines = []
    for key, row in sorted(report["maxima"].items()):
        task, _, name = key.partition("/")
        lines.append((f"xtc-page/{task}/{names[name]}", row["total"], limits[task]))
    require(any(line[0].endswith(SLOT) for line in lines), "No task route for the XTC page")
    return lines, [line for line in lines if line[1] > line[2]]
