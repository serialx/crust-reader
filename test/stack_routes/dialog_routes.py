"""The parent below a floating dialog on the X3, and the native copy of a list.

startup/replay/dialog.rs records the interval dialog over a settings list and the
percent dialog over the EPUB page. It copies the suspended parent first, then the
dialog over it. list_frame.py follows the dialog and its own copy (BELOW). This module
gives the rows of the parent, and the first paint, which copies the parent too.
A settings list has a native copy (SleepListSource.cpp). The toolbar uses it as well.
"""

import re

from linked import _elf_words, require
import replay_reader as reader

ANON = "(anonymous namespace)::"
CAPTURE = "xp_ffi::app::startup::replay::dialog::capture_parent"
UNDERLAY = "xp_native_dialog_underlay"
PERCENT = "<xp_ffi::app::epub::children::owned::Percent>::"  # The only dialog over a page.
OPERATIONS = ("band", "release", "prepare", "releasePixels", "redrawScratch", "planBytes")


class Routes:
    """The native copy of a list and its detached rows, and both parents of a dialog."""

    def __init__(self, direct, one):
        self.direct, self.one = direct, one
        self.list = one("RustActivityAdapter::captureDialogUnderlay(")
        self.copy = one("captureSleepList(")
        self.prepare = one(ANON + "SleepList::prepare(")
        self.reset = one("DetachedRows::reset(")
        self.raster = one("ListBandPresentation::paintRows(")
        self.use = one("ListBandPresentation::useDetachedUnderlay(")
        self.underlay = one("ListBandPresentation::useDetachedUnderlay(", "::_FUN(void*, XpGlyphTarget const&)")
        self.fresh = one("ListBandPresentation::releaseDetachedRows(")
        self.frozen_band = one("ListBandPresentation::Frozen::band(")
        ops = "captureListOperands("
        table = "ListBandPresentation::releaseDetachedRows("
        self.own = dict(zip(OPERATIONS, (
            one(ops, "#1}::_FUN(void*, int, int)"), one(ops, "#1}::_FUN(void*)"), self.prepare,
            one(ops, "#2}::_FUN(void*)"), one(ops, "#3}::_FUN(void*)"), one(ops, "#4}::_FUN(void*)"))))
        self.frozen = dict(band=self.frozen_band, release=one(table, "#1}::_FUN(void*)"),
                           redrawScratch=one(table, "#2}::_FUN(void*)"), planBytes=one(table, "#3}::_FUN(void*)"))
        require(self.list in direct[UNDERLAY] and UNDERLAY in direct[CAPTURE], "Changed parent of a dialog")
        require({self.use, self.reset} <= direct[self.prepare], "Changed list underlay")

    def bind(self, edge, page, elf, blocks, functions):
        """Bind the percent dialog with its page, and collect the rows of both parents."""
        require(page, "A percent dialog needs the EPUB page")
        edge("Dialog", CAPTURE, reader.ROOT, "epub/children/percent.rs:495")
        edge("RecordedList", self.raster, self.underlay, "ListBandPresentation.cpp:575")
        # Both tables of a list copy. Only the first can release and rebuild.
        words = self.table(elf, blocks, functions)
        self.base = {kind: {self.own[kind]} for kind in OPERATIONS}
        for kind, names in page.items():
            self.base[kind] |= names
        return words

    def table(self, elf, blocks, functions):
        operands = self.one("captureListOperands(")
        address = lambda name: int(functions[name]["address"], 16)
        expected = [address(self.own[kind]) for kind in OPERATIONS]
        found = {}
        for name, want in (("ops", expected), ("once", expected[:2] + [0, 0] + expected[4:])):
            refs = set(re.findall(rf"addi\s+.*?# (\w+) <captureListOperands\(.*::{name}>", blocks[operands]))
            require(len(refs) == 1, f"Missing list copy table {name}")
            words = _elf_words(elf, int(*refs, 16), 7)
            require(words and words[:6] == want and words[6] & 255 == 0, f"Changed list copy table {name}")
            found[name] = words
        return found

    def detached(self, n, kind, base):
        """The rows that one stored call of a list copy can reach. `base` names its parent's rows."""
        if n.startswith("PresentationSource::deliver("):
            return {self.own[kind]}  # The finished copy.
        if n in (self.own["band"], self.own["redrawScratch"], self.own["planBytes"]):
            return {self.frozen[kind]}  # Its frozen frame.
        if n == self.reset and kind == "release":
            return {self.frozen[kind]} | base[kind]
        if n in (self.prepare, self.underlay, self.use, self.frozen_band, self.own["releasePixels"]):
            return base[kind]  # The parent below the copy.
        if n == self.fresh:
            return set()  # Adopts a fresh output.
        return None

    def entries(self):
        """Direct entries, which are not stored slots, for replay.py: behind."""
        return {"RecordedList.parent": self.list, "RecordedList.rebuild": self.prepare,
                "RecordedList.pixels": self.frozen_band, "RecordedList.band": self.own["band"], "RecordedList.free": self.own["release"],
                "RecordedList.drop": self.own["releasePixels"], "RecordedList.size": self.own["planBytes"],
                "RecordedList.scratch": self.own["redrawScratch"]}

    def parents(self, behind, rebuild):
        """Continue below the dialog into its parent, once per kind of row.

        A capture takes the parent first and prepares it at once, so its pixels
        are ready when the dialog asks for them. Only a later sleep picture,
        which starts at the prepare of the finished copy, builds both again.
        """
        def deepest(slot):
            return behind(slot, None, True)[None]

        kinds = dict(band="band", release="free", releasePixels="drop", planBytes="size", redrawScratch="scratch")
        nested = {self.own[kind]: {None: deepest("RecordedList." + entry)} for kind, entry in kinds.items()}
        nested[self.prepare] = {None: deepest("RecordedList.rebuild") if rebuild else ((self.prepare,), 0)}
        nested[self.list] = {None: deepest("RecordedList.parent")}
        nested[reader.ROOT] = {None: deepest("EpubPage.PresentationSource.replay")}
        for name in sorted(set().union(*reader.ROWS.values())):
            ready = name in reader.ROWS["prepare"] and not rebuild
            nested[name] = {None: ((name,), 0) if ready else deepest(reader.ROW_SLOTS[name])}
        return nested

    def painting(self, writers, behind, size):
        """The first paint copies the parent below the dialog."""
        found = set()
        for task, path in sorted(set(writers)):
            page = any(n.startswith(PERCENT) for n in path)
            tail, extra = behind("EpubPage.PresentationSource.replay" if page else "RecordedList.parent", None, True)[None]
            tail = tail if page else (UNDERLAY, *tail)
            found.add(page)
            yield dict(task=task, prefix=path, pc=None, kind="parent", tail=tail, extra=extra,
                       total=size(path + tail) + extra)
        require(found == {True, False}, "Missing first paint of a floating dialog")


def join(report, rows, group="dialog"):
    """Add the detached rows of one group to the measured routes and their maxima."""
    known = {(tuple(t["chain"]), t["extra"]): i for i, t in enumerate(report["tails"])}
    for row in rows:
        ending = row["tail"], row["extra"]
        if ending not in known:
            known[ending] = len(report["tails"])
            report["tails"].append(dict(chain=row["tail"], extra=row["extra"]))
        target = f"{group} rows: " + row["kind"]
        value = dict(total=row["total"], tail=known[ending])
        report["routes"].append(dict(task=row["task"], prefix=row["prefix"], pc=row["pc"], total=row["total"],
                                     dispatch_depth=len(row["prefix"]), targets={target: value}))
        key = row["task"] + "/" + target
        if row["total"] > report["maxima"].get(key, dict(total=-1))["total"]:
            report["maxima"][key] = dict(value, task=row["task"], prefix=row["prefix"], pc=row["pc"])
