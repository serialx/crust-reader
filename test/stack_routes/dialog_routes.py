"""Stored replay of confirmation, interval and percent dialogs on the X3.

startup/replay/dialog.rs keeps one record for the three dialogs. Native
deliverDialog copies the suspended parent first, then the dialog over it
(SimpleScreenPresentation.cpp). So a list copy contains a second list copy
or an EPUB page. Bind both copies here, and measure their detached rows too:
a sleep picture asks for them again after their pixels were released.
"""

import re

from linked import _elf_words, require
import replay_owners as owners

GROUP = "Dialog"
SLOT = GROUP + ".PresentationSource.replay"
ANON = "(anonymous namespace)::"
RECORD = "xp_ffi::app::startup::replay::dialog::"
ENTRY = "xp_native_simple_band_prepare"
# The only constructors of the record: app/dialog.rs and children/percent.rs.
WRITERS = ("<xp_ffi::app::dialog::Target>::render", "<xp_ffi::app::epub::children::owned::Percent>::paint")
OPERATIONS = ("band", "release", "prepare", "releasePixels", "redrawScratch", "planBytes")
MEASURED = OPERATIONS[:4]  # The other two only return a stored value.


def writers(functions, blocks):
    """Name each function that stores the replay address, and refuse a new one."""
    ref = f'# {functions[owners.DIALOG]["address"]} <{owners.DIALOG}>'
    found = {n for n, body in blocks.items() if ref in body} - {owners.DIALOG}
    require(found == set(WRITERS), f"Review dialog receipt writers: {sorted(found)}")
    return sorted(found)


def released(image, one):
    """Prove that the shared entry gives its frame back before the delivery."""
    edge = ENTRY, one(ANON + "deliverDialog(")
    image.edge(*edge)
    image.prove_restored(*edge)
    require(edge in image.restored, "Charge the retained dialog preparation frame")
    return [dict(caller=edge[0], callee=edge[1], sites=image.restored[edge])]


class Routes:
    """The native copy of a dialog, its parent and their detached rows."""

    def __init__(self, direct, one):
        self.direct, self.one = direct, one
        self.deliver = one(ANON + "deliverDialog(")
        self.list = one("RustActivityAdapter::captureDialogUnderlay(")
        self.page = one("captureRestoredPercentPage(")
        self.copy = one("captureSleepList(")
        self.prepare = one(ANON + "SleepList::prepare(")
        self.reset = one("DetachedRows::reset(")
        self.adapter = one("PresentationSource::deliver(", "::_FUN(void*, unsigned char*, int, int)")
        self.rows = one("PresentationSource::deliver(")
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
        require({self.list, self.page, self.copy, self.rows, self.reset} <= direct[self.deliver],
                "Changed dialog delivery")
        require({self.use, self.reset} <= direct[self.prepare], "Changed list underlay")

    def bind(self, edge, bind, page, elf, blocks, functions):
        """Bind the labels and the detached rows of both parents."""
        require(page, "A percent dialog needs the EPUB page")
        one, source = self.one, "SleepListSource.cpp"
        describe = one(ANON + "describeDialog(")
        edge(GROUP, one("captureListOperands("), describe, source + ":111")
        edge(GROUP, describe, one(RECORD + "describe::<"), "SimpleScreenPresentation.cpp:")
        label = "<" + RECORD + "Device as " + RECORD + "Services>::label"
        require(label in self.direct[one(RECORD + "describe::<")], "Missing dialog label")
        footer = one(ANON + "describeDialog(", "SleepListLeaf const&)")
        edge(GROUP, one("freezeListLeaf("), footer, source + ":188")
        paint, = (n for n in self.direct if n.startswith(ANON + "describeDialog(")
                  and "(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)" in n)
        edge(GROUP, one("ListBandPresentation::stamp("), paint, "ListBandPresentation.cpp:133")
        hints = one("drawReaderUtilityFooter(")
        for theme in ("BaseTheme", "LyraTheme", "RoundedRaffTheme"):
            edge(GROUP, hints, one(theme + "::drawButtonHints("), "RustReaderDrawing.cpp:134")
        edge(GROUP, self.raster, self.underlay, "ListBandPresentation.cpp:557")
        # Both tables of a list copy. Only the first can release and rebuild.
        words = self.table(elf, blocks, functions)
        self.base = {kind: {self.own[kind]} for kind in OPERATIONS}
        for kind, names in page.items():
            self.base[kind] |= names
        for caller, kind, line in (
            (self.prepare, "prepare", "PresentationSource.h:77"),
            (self.underlay, "band", "PresentationSource.h:94"),
            (self.frozen_band, "band", "PresentationSource.h:94"),
            (self.own["releasePixels"], "releasePixels", "PresentationSource.h:91"),
        ):
            for target in sorted(self.base[kind]):
                bind(caller, target, line)
        return words

    def table(self, elf, blocks, functions):
        operands = self.one("captureListOperands(")
        address = lambda name: int(functions[name]["address"], 16)
        expected = [address(self.own[kind]) for kind in OPERATIONS]
        found = {}
        for name, want in (("ops", expected), ("once", expected[:2] + [0, 0] + expected[4:])):
            refs = set(re.findall(rf"addi\s+.*?# (\w+) <captureListOperands\(.*::{name}>", blocks[operands]))
            require(len(refs) == 1, f"Missing dialog copy table {name}")
            words = _elf_words(elf, int(*refs, 16), 7)
            require(words and words[:6] == want and words[6] & 255 == 0, f"Changed dialog copy table {name}")
            found[name] = words
        return found

    def detached(self, n, kind):
        """Return the rows that one stored call of a dialog copy can reach."""
        if n in (self.adapter, self.rows):
            return {self.own[kind]}  # The finished copy.
        if n in (self.own["band"], self.own["redrawScratch"], self.own["planBytes"]):
            return {self.frozen[kind]}  # Its frozen frame.
        if n == self.reset and kind == "release":
            return {self.frozen[kind]} | self.base[kind]
        if n in (self.prepare, self.underlay, self.use, self.frozen_band, self.own["releasePixels"]):
            return self.base[kind]  # The parent below the dialog.
        if n == self.fresh:
            return set()  # Adopts a fresh output.
        return None

    def entries(self, capture):
        """Direct entries, which are not stored slots, for replay.py: behind."""
        return {"RecordedList.parent": self.list, "RecordedList.rebuild": self.prepare,
                "RecordedList.pixels": self.frozen_band, "RecordedList.free": self.frozen["release"],
                "EpubPage.parent": capture,
                **{GROUP + ".rows." + kind: self.own[kind] for kind in MEASURED}}

    def parents(self, behind, root):
        """Continue below the dialog into its parent, once per kind of row.

        A capture takes the parent first and prepares it at once, so its pixels
        are ready when the dialog asks for them. Only a later sleep picture,
        which starts at the prepare of the finished copy, builds both again.
        """
        def deepest(slot):
            return behind(slot, None, True)[None]

        capture, = (n for n in self.direct[self.page])
        nested = {self.list: {None: deepest("RecordedList.parent")}, capture: {None: deepest("EpubPage.parent")}}
        rebuild = root == self.prepare
        pages = sorted(self.base["prepare"] - {self.prepare})
        for name in pages:
            slot = ("EpubRepeat" if name.startswith("xp_epub_repeat") else
                    "EpubShared" if name.startswith("xp_epub_rows") else "ReaderActionRepeat") + ".DetachedRows.prepare"
            nested[name] = {None: deepest(slot) if rebuild else ((name,), 0)}
        band, extra = deepest("RecordedList.pixels")
        band = (self.own["band"], *band), extra
        free, spent = deepest("RecordedList.free")
        # The parent copy frees its own frozen frame through one more reset().
        path = self.path(self.own["release"], self.reset)
        tails = {
            (self.prepare, self.prepare): deepest("RecordedList.rebuild") if rebuild else ((self.prepare,), 0),
            (self.underlay, self.own["band"]): band,
            (self.frozen_band, self.own["band"]): band,
            (self.own["releasePixels"], self.own["releasePixels"]): ((*path[:1], self.reset, *free), spent),
        }
        if root != self.own["release"]:
            tails[self.reset, self.own["release"]] = (*path, *path, *free), spent
        else:
            tails[self.reset, self.own["release"]] = (*path, *free), spent
        return nested, tails

    def path(self, a, b):
        """The one short way from a release operation to reset()."""
        def walk(n, seen):
            if n == b:
                yield seen
            elif len(seen) < 5:
                for child in sorted(self.direct[n] - set(seen)):
                    yield from walk(child, (*seen, child))
        found = list(walk(a, (a,)))
        require(found, f"Missing release path {a} -> {b}")
        return max(found, key=len)

    def painting(self, writers, to, behind):
        """The first paint copies the parent too, below the preparation frame."""
        for writer, slot in zip(WRITERS, ("RecordedList.parent", "EpubPage.parent")):
            entry = (self.list,) if slot.startswith("Recorded") else (self.page,)
            tail, extra = behind(slot, None, True)[None]
            tail = tail if tail[0] == entry[0] else entry + tail
            require(tail[0] in self.direct[ENTRY], f"Changed dialog recording {tail[0]}")
            for task, chain in sorted(set(writers[writer])):
                yield dict(task=task, prefix=chain + to(writer, ENTRY)[1:], pc=None, kind="parent",
                           tail=tail, extra=extra)

    def measure(self, paths, sites, writers, to, behind, size):
        """Follow every consumer of detached rows into a finished dialog copy."""
        result = [dict(r, total=size(r["prefix"] + r["tail"]) + r["extra"]) for r in self.painting(writers, to, behind)]
        for n in sorted(set(paths) & set(sites)):
            for site in sites[n]:
                if site["kind"] not in MEASURED or site["mode"] not in ("detached", "sleep"):
                    continue
                for task, path in sorted(set(paths[n])):
                    if path[-1].startswith(ANON + "DialogRows::prepare("):
                        continue  # A dictionary page (replay_owners.py: exclusion).
                    if site["kind"] == "prepare" and owners.pixels_ready(path, "xp_details_prepare"):
                        tail, extra = (self.prepare,), 0
                    else:
                        tail, extra = behind(GROUP + ".rows." + site["kind"], None, True)[None]
                    result.append(dict(task=task, prefix=path, pc=site["pc"], kind=site["kind"], tail=tail, extra=extra,
                                       total=size(path + tail) + extra))
        for kind in MEASURED:
            require(any(r["kind"] == kind for r in result), f"No task route for dialog rows {kind}")
        return result


def join(report, rows):
    """Add the detached dialog rows to the measured routes and their maxima."""
    known = {(tuple(t["chain"]), t["extra"]): i for i, t in enumerate(report["tails"])}
    for row in rows:
        ending = row["tail"], row["extra"]
        if ending not in known:
            known[ending] = len(report["tails"])
            report["tails"].append(dict(chain=row["tail"], extra=row["extra"]))
        target = "dialog rows: " + row["kind"]
        value = dict(total=row["total"], tail=known[ending])
        report["routes"].append(dict(task=row["task"], prefix=row["prefix"], pc=row["pc"], total=row["total"],
                                     dispatch_depth=len(row["prefix"]), targets={target: value}))
        key = row["task"] + "/" + target
        if row["total"] > report["maxima"].get(key, dict(total=-1))["total"]:
            report["maxima"][key] = dict(value, task=row["task"], prefix=row["prefix"], pc=row["pc"])
