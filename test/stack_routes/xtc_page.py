"""The XTC reader page below the shared action labels, on the linked X3 image.

The renderer keeps the root xp_xtc_replay for the open page. replay_reader.py
follows the labels of app/epub/render/actions.rs around it. This module binds
the page itself: app/epub/xtc/resident.rs with its rows, its file parser, the
status mask and the error page, which is one list of app/scene/list.rs.
Paths are relative to rust/crates/xp-ffi/src unless qualified.
"""

from collections import defaultdict
from hashlib import sha256
from pathlib import Path
import re

from graph_inventory import reachable
from linked import _elf_words, require

GROUP = "Xtc"
ROOT = "xp_xtc_replay"
PAGE = "xp_ffi::app::epub::xtc::page::resident::"
ROWS = PAGE + "rows::"
UPLOAD = ROWS + "upload"
FEED = "xp_xtc_feed"
LIST = "xp_ffi::app::scene::list::"
SHOW = LIST + "show"
ANON = "(anonymous namespace)::"
SERVICES = "<xp_ffi::xtc_owner::BookFile as xp_core::book_io::xtc_reader::Services>::"
PARSER = "xtc::RustXtcParser::{lambda"
OPERATIONS = {"band": "xp_xtc_band", "release": "xp_xtc_release", "prepare": "xp_xtc_prepare",
              "releasePixels": "xp_xtc_release_pixels"}
SLOTS = {
    GROUP + ".PresentationSource.replay": ROOT,
    GROUP + ".PresentationRows.paint": "xp_xtc_paint",
    GROUP + ".DisplaySource.paint": FEED,
    GROUP + ".DisplayPlaneSource.paint_plane": "xp_xtc_plane",
    **{f"{GROUP}.DetachedRows.{kind}": name for kind, name in OPERATIONS.items()},
}
# What the labels can hold: a page, or the frozen list of the error page.
PAINT = {"xp_xtc_paint", "xp_detached_paint"}
BAND = {OPERATIONS["band"], "xp_list_frozen_band"}
RELEASE = {OPERATIONS["release"], "xp_list_frozen_release"}
# Modules that hold only code of this page and its file parser.
OWN = ("epub/xtc/resident.rs", "epub/xtc/rows.rs", "epub/xtc/physical.rs", "/xtc_owner/mod.rs", "/xtc_owner/text.rs",
       "/xtc_owner/chapters.rs", "/xtc_owner/resident.rs", "/book_io/xtc_reader.rs", "/render_resources/xtc_status.rs")


def check_sources(root=Path(__file__).resolve().parents[2]):
    """Pin the page owner, its rows, its parser and the status mask."""
    lines = Path(__file__).with_name("xtc-page.sha256").read_text().splitlines()
    require(len(lines) == len(set(lines)) == 13, "Incomplete XTC page dependencies")
    for line in lines:
        digest, path = line.split()
        require(sha256((root / path).read_bytes()).hexdigest() == digest, f"Review XTC page replay: {path}")


def evidence(functions, blocks, elf):
    """The one writer of the root, and the table that a copied page adopts."""
    ref = f'# {functions[ROOT]["address"]} <{ROOT}>'
    writers = {n: [line for line in body.splitlines() if ref in line] for n, body in blocks.items() if ref in body}
    require(set(writers) == {"<xp_ffi::app::epub::xtc::Session>::publish", ROOT},
            f"Review XTC page writers: {sorted(writers)}")
    refs = set(re.findall(r"# (\w+) <" + ROWS + "PAGE>", blocks[PAGE + "replay"]))
    require(len(refs) == 1, "Missing XTC page table")
    ref, = refs
    words = _elf_words(elf, int(ref, 16), 7)
    expected = [int(functions[n]["address"], 16) for n in OPERATIONS.values()] + [0, 0]
    require(words and words[:6] == expected and words[6] & 255 == 0, "Changed XTC page table")
    return dict(writers=writers, address=ref, words=words)


class Routes:
    """Edges of the page and its parser services."""

    def __init__(self, direct, frames, traces, blocks, one, bind):
        self.edges = defaultdict(set)
        bound = defaultdict(set)
        page, error, lend = PAGE + "replay", ROWS + "error", ROWS + "lend"
        self.lend, self.list = lend, LIST + "replay"
        # Storage::prepare and freeze are inlined into the list, as into the splash.
        require({error, lend, "xp_native_splash_adopt"} <= direct[page] and {self.list, SHOW} <= direct[error]
                and {"<" + LIST + "Frame>::prepare", "xp_native_splash_adopt"} <= direct[self.list], "Changed XTC page or error page")

        def edge(caller, target, line, fixed=True):
            pcs = {pc for pc, _, loc in traces[caller] if any(l.split(" ")[0].endswith(line) for l in loc)}
            require(pcs and target in frames, f"Missing {line}: {caller} -> {target}")
            bind(caller, target, line)
            bound[caller] |= pcs
            if fixed:
                self.edges[caller].add(target)

        # The visitor of the labels. outgoing() adds it only to a visit.
        visit = "xp_reader_action_visit"
        edge(lend, visit, "xtc/rows.rs:233", False)
        edge(self.list, visit, "scene/list.rs:528", False)
        require("xp_ffi::app::reader_layout::chapters" in direct[error], "Changed XTC error layout")
        for name in ("valid", "record"):
            edge("xp_ui_plan_scene", PAGE + "physical::" + name, "ui_plan.rs:" + dict(valid="1558", record="1575")[name],
                 False)
        self.plan = {PAGE + "physical::valid", PAGE + "physical::record"}
        self.measure = "<xp_ui::boot::view::View>::centered"
        edge(self.measure, error + "::{closure#0}", "boot/view.rs:68", False)

        leaves = {n for n in frames if n.startswith(PARSER)}
        services = {n for n in frames if n.startswith(SERVICES)}
        require(len(leaves) == 9 and services == {SERVICES + n for n in ("ensure_open", "close_if_open", "update")},
                f"Review XTC parser services: {leaves | services}")
        # Home now constructs and releases the parser with distinct direct calls.
        home = "<xp_ffi::app::home_books::Xtc"
        require("xp_home_parser" in direct[home + ">::open"]
                and "xp_home_release_parser" in direct[home + " as core::ops::drop::Drop>::drop"],
                "Changed Home XTC parser ownership")
        identity = one(ANON + "identity(")
        resources = "rustAppResources(GfxRenderer&, MappedInputManager&)::"
        memory = {one(resources, "::_FUN(unsigned char, unsigned int)"),
                  one(resources, "::_FUN(unsigned char, unsigned char*)")}
        for caller, calls in traces.items():
            for pc, functions, _ in calls:
                inner = functions[0]
                # BookFile calls the parser leaves directly, including inlined reads and seeks.
                if inner.startswith(SERVICES) or caller.startswith(("<xp_ffi::xtc_owner::", "xp_xtc_owner_")):
                    targets = leaves
                elif caller == PAGE + "load":
                    targets = {identity}
                elif inner.startswith("<xp_ffi::app::resources::Buffer"):
                    targets = memory
                else:
                    continue
                self.edges[caller] |= targets
                bound[caller].add(pc)
        self.check_calls(direct, traces, blocks, bound)

    def check_calls(self, direct, traces, blocks, bound):
        """Reject a stored call of the page or its parser that no edge resolves."""
        graph = {n: direct.get(n, set()) | self.edges.get(n, set()) for n in {*direct, *self.edges}}
        for caller in sorted(reachable(graph, {PAGE + "replay", *SLOTS.values()} - {ROOT})):
            if caller == SHOW:
                continue  # Only a first show. A stored replay has a visitor or an output.
            missing = {pc for pc, _, lines in traces.get(caller, ()) if any(p in lines[0] for p in OWN)}
            missing -= bound[caller]
            # An outlined sequence returns through t0.
            missing = {pc for pc in missing if not re.search(rf"^{pc}:.*\sjr\s+t0$", blocks[caller], re.M)}
            require(not missing, f"Unbound call in the XTC page: {caller} {sorted(missing)}")

    def outgoing(self, n, children, visit):
        """Callees of n below the stored page. visit is the label visitor, or None for a copy."""
        if n == ROWS + "error":
            return children - {SHOW}
        if n == self.lend:
            return children | {visit} if visit else children
        if n == PAGE + "replay":
            return children - ({"xp_native_splash_adopt"} if visit else {self.lend})
        if n == self.list:
            return children - {"xp_native_splash_adopt"} | {visit} if visit else children
        if n == "xp_ui_plan_scene":
            return self.plan
        if n == self.measure:
            return children | {ROWS + "error::{closure#0}"}
        return children
