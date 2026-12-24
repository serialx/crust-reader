"""Stack routes of a list that is kept while the next screen opens, on the X3.

OwnedPresentation::visit calls the table of the kept owner. A popup layer has
its own routes in replay.py. Every other owner is a Rust screen: Home and the
reader lists of app/epub/kept_list.rs, or a list of app/scene/kept_list.rs. Each
rebuilds its list, gives that frame back, and only then hands the frozen rows to
the visitor. Measure the two halves alone. A reader list also records its popups
between them.
"""

from pathlib import Path
import struct

from linked import _elf_words, require
import toolbar_replay as toolbar
import viewer_replay as viewer

ROOT = Path(__file__).resolve().parents[2]
ANON = "(anonymous namespace)::"
SIGNATURE = "(OwnedPresentation*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
# Every owner: the rows function, which ports as HomeKept.OwnedPresentation.rows and so on, and
# the replay group with the same labels and freeze callback.
RUST = {"xp_home_kept_rows": "Home", "xp_reader_list_kept_rows": "ReaderList", "xp_wifi_kept_rows": "Wifi",
        "xp_modes_kept_rows": "Menu", "xp_delete_kept_rows": viewer.UNDERLAY}
PORT, RELEASE = "OwnedPresentation.rows", "OwnedPresentation.destroy"
# The two modules lend the frozen rows with their own function and their own copy of a strip.
READER = ("xp_ffi::app::epub::toolbar_bands::direct::deliver", toolbar.PAINT, "toolbar_bands/direct.rs:")
LIST = ("xp_ffi::app::scene::kept_list::deliver", "xp_kept_list_paint", "scene/kept_list.rs:")
DELIVERY = {name: READER if group in ("Home", "ReaderList") else LIST for name, group in RUST.items()}
# These callers never find a kept list. A selection popup accepts only the exact
# menu or list slot (replay_owners.py: exclusion). BaseTheme.cpp:621-623 leaves
# the direct popup for the transient one when an owned screen is shown.
NEVER = ("xp_ffi::app::epub::option_popup::rows::submit", ANON + "drawSourcePopup(")

# epub/kept_list.rs own_options copies the texts of the live popup. scene/kept_list.rs keeps none.
LIVE, SAVED = "OptionPopup::paintFrozen(", "SavedOptionDialog::paint("
RECORD = "ListBandPresentation::recordPopups("


def saved_popup(direct):
    """Replace the live option popup of a recorded ending by the saved copy that a kept list paints."""
    def child(parent, start, end=""):
        found = [n for n in direct[parent] if n.startswith(start) and "SavedOptionDialog" in n and n.endswith(end)]
        require(len(found) == 1, f"Changed saved popup below {parent}: {found}")
        return found[0]

    def replace(chain):
        at = next((i for i, n in enumerate(chain) if n.startswith(LIVE)), None)
        if at is None:
            return chain
        require(at and chain[at - 1].startswith(RECORD), f"Review the caller of a live popup: {chain[:at]}")
        path = list(chain)
        path[at] = child(path[at - 1], SAVED)
        for i in range(at + 1, len(path)):
            if "OptionPopup" not in chain[i]:
                # Both copies share the rest. An indirect call is in neither set.
                require(chain[i] not in direct[chain[i - 1]] or chain[i] in direct[path[i - 1]],
                        f"Changed saved popup: {path[i - 1]} does not call {chain[i]}")
                return tuple(path)
            path[i] = child(path[i - 1], path[i].split("<")[0] + "<", "const" if path[i].endswith("const") else "")
        return tuple(path)
    return replace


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


def owners(functions, elf, ports):
    """Bind the table of each owner with its replay group, and refuse a new or missing owner."""
    entries = {n for n in functions if n.endswith(SIGNATURE) and "::_FUN" not in n and not n.startswith("OwnedPresentation::")}
    expected = {ANON + "PopupPresentation::rows" + SIGNATURE}
    require(entries == expected, f"Review kept screen owners: {sorted(entries ^ expected)}")
    names = {int(row["address"], 16): n for n, row in functions.items()}
    # The port gate records every table that Rust gives to the renderer.
    require(ports[PORT] == set(RUST), f"Add the stack route of a Rust kept screen: {sorted(ports[PORT] ^ set(RUST))}")
    found = {}
    for name in RUST:
        destroy = name.removesuffix("rows") + "destroy"
        require(destroy in ports[RELEASE], f"Missing release of {name}")
        places = tables(elf, int(functions[name]["address"], 16))
        words = [_elf_words(elf, at, 2) for at in places]
        require(len(words) == 1 and words[0] and names.get(words[0][1]) == destroy, f"Changed kept screen table of {name}")
        found[name] = dict(address=f"{places[0]:x}", words=words[0])
    return dict(RUST), found


def measure(callers, paths, visitors, groups, chain, rebuild, delivery, size):
    """The rebuild and the visitor of one kept list, below every caller that can show it."""
    require(groups == RUST, f"Unmeasured kept lists: {groups}")
    for caller in sorted(callers):
        if caller.startswith(NEVER):
            continue
        tails = [(kind, (*chain, *tail), extra)
                 for name, group in sorted(groups.items()) for kind, tail, extra in rebuild(name, group)]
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
    ROOT = f"<{CHILDREN}list_navigation::Navigation>::rebuild"
    VISIT = ANON + "visit(XpReaderListDelivery&"
    FILES = "xp_ffi::app::files::device::paint::"
    LIBRARY = "xp_ffi::app::library_list::session::paint::"
    MENU = {f"<{CHILDREN}menu_underlay::ChapterNavigation>::rows", f"<{CHILDREN}menu_underlay::Completed>::build",
            f"core::ptr::drop_glue::<alloc::boxed::Box<{CHILDREN}owned::ListFrame>>",
            CHILDREN + "menu_underlay::deliver_navigation"}
    ENTRY = {
        "files": {FILES + "replay"},
        "library": {f"<{LIBRARY}Navigation>::replay"},
        "reader": MENU,
        "finished": {f"<{CHILDREN}end::navigation::EndNavigation>::rows"},
    }
    DRAWING = f"<{CHILDREN}list::Drawing>::label"
    LABEL = {"files": FILES + "text", "library": LIBRARY + "text", "reader": DRAWING, "finished": DRAWING}
    # The rows behind Drawing, a trait object.
    TEXT = {"reader": ("menu_view::MenuRows", "chapter_view::ChapterRows"), "finished": ("end::EndRows",)}

    def __init__(self, direct, prepare, delivery, label, bind):
        self.direct, self.prepare, self.delivery, self.label = direct, prepare, delivery, label
        known = set().union(*self.ENTRY.values())
        found = {n for n in direct[self.ROOT] if not n.startswith("OUTLINED_FUNCTION_")}
        require(found == known, f"Review the kinds of a kept reader list: {sorted(found ^ known)}")
        for name in self.LABEL.values():
            bind(label, name, "ReaderListPresentation.cpp:")
        self.rows = {kind: {bind(self.DRAWING, f"<{self.CHILDREN}{rows} as {self.CHILDREN}list::Rows>::text",
                                 "children/list.rs:") for rows in names} for kind, names in self.TEXT.items()}
        # Without a visitor and an output the checked frame leaves this route before its popups.
        native = " ".join((ROOT / "src/components/ReaderListPresentation.cpp").read_text().split())
        require("if (!request.visit && !request.out) { // A kept list adds its popups after this deep route has returned. "
                "*static_cast<ListBandPresentation**>(request.context) = frame.release(); return &request; } "
                "return ListBandPresentation::deliver(" in native, "Review the delivery of a kept reader list")
        lent = " ".join((ROOT / "rust/crates/xp-ffi/src/app/epub/children/displayed.rs").read_text().split())
        lent = lent[lent.index("fn kept("):]
        require("visit: None, context: ptr::from_mut(frame).cast(), out: ptr::null_mut()," in lent[:lent.index("}")],
                "Review the loan of a kept reader list")

    def outgoing(self, n, kind):
        """The callees that depend on the kind, or None."""
        if n == self.ROOT:
            return self.direct[n] - set().union(*(names for k, names in self.ENTRY.items() if k != kind))
        if n == self.prepare:
            return {self.delivery}
        if n.startswith(self.VISIT) and "::_FUN" not in n:
            return {c for c in self.direct[n] if not c.startswith("ListBandPresentation::deliver(")}
        if n == self.label:
            return self.direct[n] | {self.LABEL[kind]}
        if n == self.DRAWING:
            return self.direct[n] | self.rows[kind]
        return None
