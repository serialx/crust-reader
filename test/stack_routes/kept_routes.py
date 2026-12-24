"""Stack routes of a list that is kept while the next screen opens, on the X3.

OwnedPresentation::visit calls the table of the kept owner. A popup layer has
its own routes in replay.py. The other owners are NavigationList subclasses:
NavigationList::rows rebuilds the list, gives that frame back, and only then
hands the frozen rows to the visitor. Measure the two halves alone.
"""

from pathlib import Path
import struct

from linked import _elf_words, require
import viewer_replay as viewer

ROOT = Path(__file__).resolve().parents[2]
ANON = "(anonymous namespace)::"
END = "EndNavigation"  # The only kept list without a stored replay of its own.
ROWS = "NavigationList::rows("
SIGNATURE = "(OwnedPresentation*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
# Every owner and the replay group with the same labels and freeze callback.
REBUILDS = {
    ANON + "JoinNetworkOrigin::rebuild(": "Menu",
    ANON + "WifiOrigin::rebuild(": "Wifi",
    ANON + "ReaderListNavigation::rebuild(": "ReaderList",
    ANON + "HomeNavigation::rebuild(": "Home",
    ANON + "DeleteConfirmationOrigin::rebuild(": viewer.UNDERLAY,
    "EndOfBookOptions::Navigation::rebuild(": END,
}
# These callers never find a kept list. A selection popup accepts only the exact
# menu or list slot (replay_owners.py: exclusion). BaseTheme.cpp:621-623 leaves
# the direct popup for the transient one when an owned screen is shown.
NEVER = ("xp_ffi::app::epub::option_popup::rows::submit", ANON + "drawSourcePopup(")


def tables(elf, word):
    """Addresses of every aligned loaded word with this value."""
    phoff = struct.unpack_from("<I", elf, 28)[0]
    phsize, phnum = struct.unpack_from("<HH", elf, 42)
    found = []
    needle = struct.pack("<I", word)
    for index in range(phnum):
        kind, offset, address, _, filled = struct.unpack_from("<IIIII", elf, phoff + index * phsize)
        if kind != 1:
            continue
        at = elf.find(needle, offset, offset + filled)
        while at >= 0:
            if (address + at - offset) % 4 == 0:
                found.append(address + at - offset)
            at = elf.find(needle, at + 1, offset + filled)
    return sorted(set(found))


def owners(functions, elf):
    """Bind each table with NavigationList::rows to its rebuild function, and refuse a new owner."""
    entries = {n for n in functions if n.endswith(SIGNATURE) and "::_FUN" not in n and not n.startswith("OwnedPresentation::")}
    expected = {ANON + "PopupPresentation::rows" + SIGNATURE, ROWS[:-1] + SIGNATURE}
    require(entries == expected, f"Review kept screen owners: {sorted(entries ^ expected)}")
    rust = sorted(n for n in functions if "xp_ffi::app::scene::kept::" in n)
    require(not rust, f"Add the stack route of a Rust kept screen: {rust}")
    names = {int(row["address"], 16): n for n, row in functions.items()}
    found = {}
    for address in tables(elf, int(functions[ROWS[:-1] + SIGNATURE]["address"], 16)):
        words = _elf_words(elf, address, 3)
        require(words and words[1] in names and words[2] in names, f"Changed kept list table {address:x}")
        found[names[words[2]]] = dict(address=f"{address:x}", words=words)
    return check(found)


def check(found):
    """Name the replay group of each linked rebuild. An unknown or missing one stops the audit."""
    groups = {}
    for start, group in REBUILDS.items():
        matches = [n for n in found if n.startswith(start)]
        require(len(matches) == 1, f"Missing kept list route {start}: {matches}")
        groups[matches[0]] = group
    require(groups.keys() == found.keys(), f"Unmeasured kept lists: {sorted(found.keys() - groups.keys())}")
    return groups, found


def measure(callers, paths, visitors, groups, chain, rebuild, delivery, size):
    """The rebuild and the visitor of one kept list, below every caller that can show it."""
    require(set(groups.values()) == set(REBUILDS.values()), f"Unmeasured kept lists: {groups}")
    for caller in sorted(callers):
        if caller.startswith(NEVER):
            continue
        tails = [(kind, (*chain, *tail), extra) for name, group in sorted(groups.items())
                 for kind, tail, extra in rebuild(name, group)]
        if caller in visitors:
            tails += [("visitor", (*chain, *tail), extra) for tail, extra in delivery(visitors[caller])]
        for task, path in sorted(set(paths[caller])):
            for kind, tail, extra in tails:
                yield dict(task=task, prefix=path, pc=None, kind=kind, tail=tail, extra=extra,
                           total=size(path + tail) + extra)


def chunks(direct, descend, size):
    """Bound the drop of the file name chunks, which the call graph shows as a recursion.

    files/storage.rs: Chunk::drop takes each next chunk out of the chain first.
    The box that it drops there has no next chunk, so one more level is the last.
    """
    chunk = "xp_ffi::app::files::storage::Chunk"
    glue = f"core::ptr::drop_glue::<alloc::boxed::Box<{chunk}>>"
    option = f"core::ptr::drop_glue::<core::option::Option<alloc::boxed::Box<{chunk}>>>"
    drop = f"<{chunk} as core::ops::drop::Drop>::drop"
    free = "heap_caps_free"
    require(direct[glue] <= {glue, option, drop, free} and direct[drop] <= {glue, option}
            and direct[option] <= {glue}, "Changed drop of the file name chunks")
    source = (ROOT / "rust/crates/xp-ffi/src/app/files/storage.rs").read_text()
    require("while let Some(mut next) = self.next.take() {\n            self.next = next.next.take();" in source,
            "Review the drop of the file name chunks")
    tail, extra = descend(free)
    level = max(((glue, *tail), (glue, drop)), key=size)
    return {glue: {None: ((glue, drop, option, *level), extra)}}


def card(direct, roots, frames):
    """Charge the two card calls of NextBookFinder::readNextLabels that have no measured root.

    The move assignment closes the previous file, like ~HalFile in replay.py. The
    rewind seeks to zero, below a smaller frame than the measured seek.
    """
    move, rewind, seek = "HalFile::operator=(HalFile&&)", "HalFile::rewindDirectory()", "HalFile::seek(unsigned int)"
    base = "FsBaseFile::seekSet(unsigned long long)"
    require(base in direct[seek] and frames[rewind] <= frames[seek]
            and direct[rewind] <= direct[seek] | direct[base] | {"FsBaseFile::isDir() const"},
            "Changed rewind of a folder")
    return {move: {None: ((move,), roots["HalFile::close()"]["returning"]["bytes"])},
            rewind: {None: ((rewind,), roots[seek]["returning"]["bytes"] - frames[rewind])}}


class ReaderLists:
    """One saved reader list holds one kind of screen. Follow each kind alone.

    epub/children/list_navigation.rs chooses the kind. Each arm sends its own
    label function with the combined commands (BandResources), never a loan.
    """

    CHILDREN = "xp_ffi::app::epub::children::"
    ROOT = "xp_app_reader_list_navigation_rows"
    FILES = "xp_ffi::app::files::device::paint::"
    LIBRARY = "xp_ffi::app::library_list::session::paint::"
    ENTRY = {
        "files": {FILES + "replay"},
        "library": {f"<{LIBRARY}Navigation>::replay"},
        "reader": {f"<{CHILDREN}menu_underlay::ChapterNavigation>::rows", f"<{CHILDREN}menu_underlay::Completed>::build",
                   f"core::ptr::drop_glue::<alloc::boxed::Box<{CHILDREN}owned::ListFrame>>",
                   CHILDREN + "menu_underlay::deliver_navigation"},
    }
    DRAWING = f"<{CHILDREN}list::Drawing>::label"
    LABEL = {"files": FILES + "text", "library": LIBRARY + "text", "reader": DRAWING}

    def __init__(self, direct, prepare, delivery, label, bind):
        self.direct, self.prepare, self.delivery, self.label = direct, prepare, delivery, label
        known = set().union(*self.ENTRY.values())
        found = {n for n in direct[self.ROOT] if not n.startswith("OUTLINED_FUNCTION_")}
        require(found == known, f"Review the kinds of a kept reader list: {sorted(found ^ known)}")
        for name in self.LABEL.values():
            bind(label, name, "ReaderListPresentation.cpp:")
        self.rows = {bind(self.DRAWING, f"<{self.CHILDREN}{rows} as {self.CHILDREN}list::Rows>::text", "children/list.rs:")
                     for rows in ("menu_view::MenuRows", "chapter_view::ChapterRows")}

    def outgoing(self, n, kind):
        """The callees that depend on the kind, or None."""
        if n == self.ROOT:
            return self.direct[n] - set().union(*(names for k, names in self.ENTRY.items() if k != kind))
        if n == self.prepare:
            return {self.delivery}
        if n == self.label:
            return self.direct[n] | {self.LABEL[kind]}
        if n == self.DRAWING:
            return self.direct[n] | self.rows
        return None
