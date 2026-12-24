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
import popup_layer as popups
import toolbar_replay as toolbar

ROOT = Path(__file__).resolve().parents[2]
ANON = "(anonymous namespace)::"
SIGNATURE = "(OwnedPresentation*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
# Every owner: the rows function, which ports as HomeKept.OwnedPresentation.rows and so on, and
# the replay group with the same labels and freeze callback.
RUST = {"xp_home_kept_rows": "Home", "xp_reader_list_kept_rows": "ReaderList", "xp_wifi_kept_rows": "Wifi",
        "xp_modes_kept_rows": "Menu", "xp_delete_kept_rows": "Dialog"}
PORT, RELEASE = "OwnedPresentation.rows", "OwnedPresentation.destroy"
# The two modules lend the frozen rows with their own function and their own copy of a strip.
READER = ("xp_ffi::app::epub::toolbar_bands::direct::deliver", toolbar.PAINT, "toolbar_bands/direct.rs:")
LIST = ("xp_ffi::app::scene::kept_list::deliver", "xp_kept_list_paint", "scene/kept_list.rs:")
DELIVERY = {name: READER if group == "ReaderList" else LIST for name, group in RUST.items()}
# Lists that the Rust list frame records again. memo.rs: lend gives lend_recorded a closure, which
# calls the stored rebuild function of the list. The function gives its frame back before the rows are lent.
MEMO = "xp_ffi::app::scene::list::memo::lend::<{}>::{{closure#0}}"
LEND = "xp_ffi::app::scene::kept_list::lend_recorded"
# Name of the rows function: the closure (MEMO.format of the operands) and the rebuild function.
DIALOG = "xp_ffi::app::startup::replay::dialog::kept::"
NAVIGATION = "xp_ffi::app::home::bands::navigation::"
RECORDED = {"xp_delete_kept_rows": (MEMO.format(DIALOG + "Question"), DIALOG + "rebuild"),
            "xp_home_kept_rows": (MEMO.format(NAVIGATION + "Navigation"),
                                  f"<{NAVIGATION}xp_home_kept_rows::{{closure#0}} as core::ops::function::FnOnce<"
                                  f"(&xp_ffi::app::scene::list::memo::Kept<{NAVIGATION}Navigation>, "
                                  "*mut core::ffi::c_void)>>::call_once")}


def lending(name):
    """The functions of one kept list from its table to the function that lends the rows."""
    return (name, LEND) if name in RECORDED else (name,)


def recording(name, n, below):
    """The calls of a kept list while it records its rows again, or None outside of its own steps."""
    closure, rebuild = RECORDED.get(name, (None, None))
    steps = {LEND: {closure}, closure: {rebuild}} if closure else {name: set()}
    if n not in steps:
        return None
    return below - {DELIVERY[name][0]} | steps[n]  # The visitor runs after the rebuild.


# These callers never find a kept list. A selection popup accepts only the exact
# menu or list slot (replay_owners.py: exclusion). overlay.rs: submit makes a
# layer instead when an owned screen is shown.
NEVER = (popups.ASK,)


def check_options(root=ROOT):
    """A list of the Rust frame is never kept with options above it, only with messages."""
    memo, layers = (" ".join((root / "rust/crates/xp-ffi/src/app/scene/list" / name).read_text().split())
                    for name in ("memo.rs", "layers.rs"))
    keep = memo[memo.index("unsafe fn keep<T>("):]
    require("if memo.receipt.has_options() { return kept::keep::<Kept<T>>(None); }" in keep[:keep.index("operands: operands()")]
            and "popups.any(|p| !matches!(p, Entry::Message(..)))" in layers, "Review the options above a kept list")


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
    require(not entries, f"Review native owners of a kept screen: {sorted(entries)}")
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
