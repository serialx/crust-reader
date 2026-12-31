"""Stack routes of a list that is kept while the next screen opens, on the X3.

OwnedPresentation::visit calls the table of the kept owner. A popup layer has
its own routes in replay.py. Every other owner is a Rust screen: Home and the
reader lists of epub/children/list_navigation.rs, or a list of one screen. Each
rebuilds its list, gives that frame back, and only then hands the frozen rows to
the visitor. Measure the two halves alone. A reader list also records its popups
between them (layered.rs: Again::give).
"""

from pathlib import Path
import re
import struct

from linked import _elf_words, require
import list_frame
import popup_layer as popups

ROOT = Path(__file__).resolve().parents[2]
ANON = "(anonymous namespace)::"
SIGNATURE = "(OwnedPresentation*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
# Every owner: the rows function, which ports as HomeKept.OwnedPresentation.rows and so on, and
# the replay group with the same labels and freeze callback.
RUST = {"xp_home_kept_rows": "Home", "xp_reader_list_kept_rows": "ReaderList", "xp_wifi_kept_rows": "Wifi",
        "xp_modes_kept_rows": "Menu", "xp_delete_kept_rows": "Dialog"}
PORT, RELEASE = "OwnedPresentation.rows", "OwnedPresentation.destroy"
# One function lends the frozen rows, with its own copy of a strip.
LIST = ("xp_ffi::app::scene::kept_list::deliver", "xp_kept_list_paint", "scene/kept_list.rs:")
DELIVERY = dict.fromkeys(RUST, LIST)
# Lists that the Rust list frame records again. memo.rs: lend gives lend_recorded a closure, which
# calls the stored rebuild function of the list. The function gives its frame back before the rows are lent.
MEMO = "xp_ffi::app::scene::list::memo::lend::<{}>::{{closure#0}}"
LEND = "xp_ffi::app::scene::kept_list::lend_recorded"
# Name of the rows function: the closure (MEMO.format of the operands) and the rebuild function. A
# closure of the screen itself, without memo.rs, records the list alone.
LISTS = "ReaderList"
DIALOG = "xp_ffi::app::startup::replay::dialog::kept::"
NAVIGATION = "xp_ffi::app::home::bands::navigation::"
RECORDED = {"xp_delete_kept_rows": (MEMO.format(DIALOG + "Question"), DIALOG + "rebuild"),
            "xp_home_kept_rows": (MEMO.format(NAVIGATION + "Navigation"),
                                  f"<{NAVIGATION}xp_home_kept_rows::{{closure#0}} as core::ops::function::FnOnce<"
                                  f"(&xp_ffi::app::scene::list::memo::Kept<{NAVIGATION}Navigation>, "
                                  "*mut core::ffi::c_void)>>::call_once"),
            "xp_reader_list_kept_rows": ("xp_ffi::app::epub::children::list_navigation::xp_reader_list_kept_rows::{closure#0}",
                                         None),
            "xp_wifi_kept_rows": (MEMO.format("xp_ffi::app::wifi::kept::Rows"), "xp_ffi::app::wifi::kept::rebuild"),
            "xp_modes_kept_rows": (MEMO.format("xp_ui::model::ListState"), "xp_ffi::app::network_modes::kept::rebuild")}


# Every list is recorded again, so the frozen rows are the rows of the Rust list frame.
PIXELS = "ListFrame.DetachedRows.band"


def lending(name):
    """The functions of one kept list from its table to the function that lends the rows."""
    require(name in RECORDED, f"A kept list without a record: {name}")
    return name, LEND


def outlined(closure, direct, blocks, frames):
    """The shared code that calls the rebuild function for the closures of memo.rs, or None.

    The closures are equal, so the compiler can move their whole body into one function without
    a frame. Only these closures may jump to it, because its call has no source line.
    """
    shared = {n for n in direct[closure] if n.startswith("OUTLINED_FUNCTION_")}
    if not shared:
        return None
    require(direct[closure] == shared and len(shared) == 1, f"Review the closure of a kept list: {closure}")
    name, = shared
    users = {n for n, children in direct.items() if name in children}
    require(users <= {memo for memo, rebuild in RECORDED.values() if rebuild} and frames[name] == 0
            and re.search(r"\blw\s+(\w+),0\(\w+\)\n\w+:\s+\w+\s+jr\s+\1\s*$", blocks[name]),
            f"Review the shared closure of a kept list: {name}")
    return name


def recording(name, n, below):
    """The calls of a kept list while it records its rows again, or None outside of its own steps."""
    closure, rebuild = RECORDED.get(name, (None, None))
    steps = {LEND: {closure}, **({closure: {rebuild}} if rebuild else {})} if closure else {name: set()}
    if n not in steps:
        return None
    return below - {DELIVERY[name][0]} | steps[n]  # The visitor runs after the rebuild.


# These callers never find a kept list. A selection popup accepts only the exact
# menu or list slot (replay_owners.py: exclusion). overlay.rs: submit makes a
# layer instead when an owned screen is shown.
NEVER = (popups.ABOVE,)


def check_options(root=ROOT):
    """A list of the Rust frame is never kept with options above it, only with messages."""
    memo, layers = (" ".join((root / "rust/crates/xp-ffi/src/app/scene/list" / name).read_text().split())
                    for name in ("memo.rs", "layers.rs"))
    keep = memo[memo.index("unsafe fn keep<T>("):]
    require("if memo.receipt.has_options() { return kept::keep::<Kept<T>>(None); }" in keep[:keep.index("operands: operands()")]
            and "popups.any(|p| !matches!(p, Entry::Message(..)))" in layers, "Review the options above a kept list")


def tries(symbols):
    """Read-only arrays of bytes embedded by xp-layout/src/hyphen/data.rs, never callback tables."""
    for line in symbols:
        match = re.fullmatch(r"([0-9a-f]+) ([0-9a-f]+) r xp_layout::hyphen::data::([A-Z]{2})", line)
        if match:
            yield int(match[1], 16), int(match[2], 16), match[3].lower()


def trie_word(elf, place, at, data):
    for base, size, language in data:
        if base <= place and place + 4 <= base + size:
            trie = (ROOT / f"rust/crates/xp-layout/data/hyph/{language}.bin").read_bytes()
            start = at - (place - base)
            return start >= 0 and place + 4 <= base + len(trie) and elf.startswith(trie, start)
    return False


def tables(elf, word, data=()):
    """All aligned loaded matches except words proven to be hyphenation bytes."""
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
            place = address + at - offset
            if place % 4 == 0 and not trie_word(elf, place, at, data):
                found.append(place)
            at = elf.find(needle, at + 1, offset + filled)
    return sorted(set(found))


def owners(functions, elf, ports, symbols=()):
    """Bind the table of each owner with its replay group, and refuse a new or missing owner."""
    entries = {n for n in functions if n.endswith(SIGNATURE) and "::_FUN" not in n and not n.startswith("OwnedPresentation::")}
    require(not entries, f"Review native owners of a kept screen: {sorted(entries)}")
    names = {int(row["address"], 16): n for n, row in functions.items()}
    # The port gate records every table that Rust gives to the renderer.
    require(ports[PORT] == set(RUST), f"Add the stack route of a Rust kept screen: {sorted(ports[PORT] ^ set(RUST))}")
    data = list(tries(symbols))
    found = {}
    for name in RUST:
        destroy = name.removesuffix("rows") + "destroy"
        require(destroy in ports[RELEASE], f"Missing release of {name}")
        places = tables(elf, int(functions[name]["address"], 16), data)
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
    """One reader list record, shown or kept, holds one kind of screen. Follow each kind alone.

    epub/children/displayed.rs draws every kind with the same functions. The kind selects the
    text function of its labels, the leaves that the screen draws itself, and for a kept list
    the rebuild (list_navigation.rs). Kind "reader" is any reader child, the end page and the
    percent dialog, or as a kept list the menu and the contents.
    """

    CHILDREN = "xp_ffi::app::epub::children::"
    SHOWN = CHILDREN + "displayed::"
    ROOT = f"<{CHILDREN}list_navigation::Navigation>::rebuild"
    # Every kind: a refused list drops its frame.
    REFUSED = {"core::ptr::drop_glue::<alloc::boxed::Box<xp_ffi::app::scene::list::layered::Storage>>",
               "core::ptr::drop_glue::<xp_ffi::app::scene::list::layered::Again>"}
    REPLAY, ROWS, TEXT = "xp_reader_list_replay", SHOWN + "list_rows", SHOWN + "label"
    RESOURCE, HEADER = SHOWN + "resource", f"<{SHOWN}Recording>::library_header"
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
    DRAWING, LAYERS = f"<{CHILDREN}list::Drawing>::label", f"<{CHILDREN}menu_underlay::Layers>::label"
    LABEL = {"files": FILES + "text", "library": LIBRARY + "text", "reader": DRAWING, "finished": DRAWING}
    RECORDED = {"files": FILES + "replay_label", "library": LIBRARY + "replay_label"}
    # The rows behind Drawing, a trait object.
    OWNERS = {"reader": ("menu_view::MenuRows", "chapter_view::ChapterRows"), "finished": ("end::EndRows",)}
    # Only the percent dialog has a key pad, and only Library marks its sorted column.
    CUSTOM = {"reader": "xp_keypad_footer_leaf", "library": "xp_library_mark_leaf"}
    CALL = "(self.text)(self.owner, handle)"

    def __init__(self, direct, traces, bind):
        self.direct = direct
        known = set().union(*self.ENTRY.values())
        found = {n for n in direct[self.ROOT] if not n.startswith("OUTLINED_FUNCTION_")} - self.REFUSED
        require(found == known, f"Review the kinds of a kept reader list: {sorted(found ^ known)}")
        require(self.ROWS in direct[self.REPLAY] and self.HEADER in direct[self.RESOURCE]
                and set(self.RECORDED.values()) <= direct[self.TEXT], "Review the replay of a reader list")
        source = (ROOT / "rust/crates/xp-ffi/src/app/epub/children/displayed.rs").read_text().splitlines()
        line, = (i for i, text in enumerate(source, 1) if self.CALL in text)
        place = f"children/displayed.rs:{line}"
        self.readers = {n for n, calls in traces.items()
                        if any(where.split(" ")[0].endswith(place) for _, _, places in calls for where in places)}
        require(self.HEADER in self.readers, "Missing the labels of a reader list")
        for name in sorted(self.readers):
            for target in (self.TEXT, self.LAYERS, *self.LABEL.values()):
                bind(name, target, place)
        self.rows = {kind: {bind(self.DRAWING, f"<{self.CHILDREN}{rows} as {self.CHILDREN}list::Rows>::text",
                                 "children/list.rs:") for rows in names} for kind, names in self.OWNERS.items()}

    def outgoing(self, n, kind, kept):
        """The callees that depend on the kind, or None. Without a kind follow all of them."""
        calls = self.direct[n]
        if kind is None:
            require(not kept, "Follow one kind of a kept reader list at a time")
            if n in self.readers:
                return calls | {self.TEXT, self.LAYERS}
            if n == self.DRAWING:
                return calls | set().union(*self.rows.values())
            return calls | set(self.CUSTOM.values()) if n == list_frame.DRAW else None
        if n == self.ROOT:
            return calls - set().union(*(names for k, names in self.ENTRY.items() if k != kind))
        if n == self.REPLAY and kind != "reader":
            return {self.ROWS}  # Only the percent dialog rebuilds its rows.
        if n in self.readers:
            return calls | ({self.LABEL[kind]} if kept else {self.TEXT, self.LAYERS} if kind == "reader" else {self.TEXT})
        if n == self.TEXT:
            return calls - {name for k, name in self.RECORDED.items() if k != kind}
        if n == self.DRAWING:
            return calls | self.rows[kind]
        if n == self.RESOURCE and kind != "library":
            return calls - {self.HEADER}
        if n == list_frame.DRAW:
            return calls | ({self.CUSTOM[kind]} if kind in self.CUSTOM else set())
        return None
