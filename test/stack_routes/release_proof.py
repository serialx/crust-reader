"""Linked paths specific to the X3 gh_release profile."""

import re

import platform_names


def selection_release(chain, i, leaves, blocks, call_edge):
    """RustEpubResources.cpp:1348 calls clear, which resizes to zero
    (DictHtmlPages.h:30–33). Unlike default, release retains both bodies.
    """
    slot, = [row for row in leaves if row["field"] == "child_definition_selection_release"]
    caller = slot["function"]
    resize = "HtmlPages::resize(unsigned int)"
    drop = "std::default_delete<Page>::operator()(Page*) const [clone .isra.0]"
    free = "operator delete(void*)"
    assert chain[i-1:i+2] == [caller, "std::unique_ptr<Page, std::default_delete<Page> >::~unique_ptr()", free]
    assert re.search(r"\bli\s+a1,0\n[^\n]*\baddi\s+a0,a0,160\n[^\n]*\bj\s+", blocks[caller])
    path = [caller, resize, drop, free]
    edges = [call_edge(a, b) for a, b in zip(path, path[1:])]
    assert int(edges[0]["caller_address"], 16) == int(slot["address"], 16)
    assert [(edge["caller_frame"], edge["callee"]["op"]) for edge in edges] == [
        (0, "tail"), (16, "jal"), (16, "tail")
    ]
    assert edges[-1]["callee"]["frame"] == 0
    chain[i:i+1] = [resize, drop]
    return edges


def clipping_error(caller, tail, blocks, call_edge):
    # clippings/native.rs:194 inlines Native::log at level 1. Store::error
    # tests the enabled slot at 188 before passing the logger at 184.
    assert caller == "<xp_ffi::app::clippings::Store<xp_ffi::app::clippings_native::Native, 16>>::error"
    assert tail == ["<xp_ffi::app::clippings_native::Native as xp_ffi::app::clippings::io::Io>::log",
                    "xp_ffi::app::epub::book_owner::log::formatted"]
    assert re.search(r"lw\s+(\w+),188\(a0\).*?li\s+a0,1\n[^\n]*jalr\s+\1\n"
                     r"[^\n]*beqz\s+a0,.*?lw\s+a0,184\(s0\)", blocks[caller], re.S)
    edge = call_edge(caller, tail[1])
    assert (edge["caller_frame"], edge["callee"]["op"], edge["callee"]["frame"]) == (32, "tail", 304)
    return edge


def popup_allocation(slot, functions, blocks):
    # RustEpubResources.cpp:1109. The nothrow helper is inlined in the
    # popup_open leaf. Check the failure exit as well as the constructor.
    caller = slot["function"]
    fn = functions[caller]
    assert int(fn["address"], 16) == int(slot["address"], 16)
    assert fn["frame"] == 16
    assert [(c["name"], c["frame"]) for c in fn["calls"] if c["name"] != "memset"] == [
        ("malloc", 0), ("OptionPopup::OptionPopup()", 16)
    ]
    assert [c["name"] for c in fn["calls"]] == ["malloc", "memset", "OptionPopup::OptionPopup()"]
    site = re.search(r"li\s+a0,704\b.*?<malloc>\n[^\n]*mv\s+s0,a0\n[^\n]*beqz\s+a0,(\w+) "
                     r".*?li\s+a2,704\b.*?<memset>.*?<OptionPopup::OptionPopup\(\)>\n\1:", blocks[caller], re.S)
    assert site
    return dict(slot=slot, calls=fn["calls"], instructions=site[0])


def rename_log(move, error, logger, log, slot, blocks, call_edge):
    # book_owner/log.rs:28–42. with_tail is always inlined at level 1.
    assert slot["function"] == log and slot["index"] == 46 and slot["fixed_frame"] == 64
    assert re.search(r"mv\s+(s[23]),a0\n.*?\bjalr\s+\1\b", blocks[logger], re.S)
    incoming = call_edge(move, error)
    assert incoming["caller_frame"] == 272 and incoming["callee"]["frame"] == 32
    method = "<xp_ffi::app::clippings_native::Native as xp_ffi::app::clippings::io::Io>::log"
    return [incoming, clipping_error(error, [method, logger], blocks, call_edge), slot]


def assign(chain, i, call_edge):
    # KOReaderCredentialStore.cpp:73 calls slot(field).assign(...). Charge
    # all out-of-line growth helpers, including both sibling jumps.
    string = "std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >::"
    growth = [string + suffix for suffix in (
        "assign(char const*, unsigned int)",
        "_M_replace(unsigned int, unsigned int, char const*, unsigned int)",
        "_M_mutate(unsigned int, unsigned int, char const*, unsigned int)",
        "_M_create(unsigned int&, unsigned int)",
        "_S_allocate(std::allocator<char>&, unsigned int)",
    )]
    assert chain[i] == "xp_ko_store_assign" and chain[i+3] == "malloc"
    path = [chain[i], *growth, "operator new(unsigned int)", chain[i+3]]
    edges = [call_edge(a, b) for a, b in zip(path, path[1:])]
    assert [e["caller_frame"] for e in edges] == [32, 0, 48, 48, 16, 16, 16]
    chain[i+1:i+3] = path[1:-1]
    return edges


def library_slot(field, index, caller, old, callee, blocks, call_edge):
    # xp_library_physical.h:24–27 declares both arguments as pointers.
    # The release symbol has '*' in both the lambda and thunk signature.
    expected, args, child = {
        "layout": (6, "XpUiLibraryLayout*", "UITheme::getContentArea(GfxRenderer const&)"),
        "summary": (9, "XpLibraryStats const*, bool", "logPrintf(char const*, char const*, char const*, ...)"),
    }[field]
    assert index == expected
    symbol = "XP_LIBRARY_PHYSICAL::{lambda(" + args + ")#}::_FUN("
    assert re.sub(r"#\d+}", "#}", old) == symbol + args.replace("*", "") + ")"
    assert re.sub(r"#\d+}", "#}", callee) == symbol + args + ")"
    site = re.search(r"addi\s+(\w+),\1,-?\d+ # \w+ <XP_LIBRARY_PHYSICAL>.*?"
                     rf"\blw\s+(\w+),{index*4}\(\1\)\n[^\n]*addi\s+a0,sp,\d+\n[^\n]*jalr\s+\2\b",
                     blocks[caller], re.S)
    assert site
    edge = call_edge(callee, child)
    assert edge["caller_frame"] == 32
    return dict(dispatch=site[0], outgoing=edge)


def opds_leaf(key, functions, call_edge):
    # OpdsBrowserNative.cpp:32–35. The wrapper in ContentCrypto.cpp:8
    # folds into the table callback. Follow the branch to the linked body.
    fn = functions[key]
    assert fn["frame"] == 80
    assert [(c["name"], c["frame"]) for c in fn["calls"]] == [
        ("freeink::content::WolfsslCrypto::WolfsslCrypto()", 16),
        ("wc_Sha256Hash", 0),
        ("freeink::content::WolfsslCrypto::~WolfsslCrypto()", 16),
    ]
    tail = call_edge("wc_Sha256Hash", "wc_Sha256Hash_ex.constprop.0")
    assert tail["callee"]["op"] == "tail" and tail["callee"]["frame"] == 32
    return [*fn["calls"], tail]


def popup_input(slot, call_edge):
    # RustEpubResources.cpp:1139, OptionPopup.h:87. GCC folded handleInput
    # into the slot. Price both the direct and button paths to confirm.
    assert slot["index"] == 44 and slot["fixed_frame"] == 96
    leaf = slot["function"]
    buttons = "OptionPopup::handleButtons(bool, bool, bool, bool, std::function<void ()> const&)"
    confirm = "OptionPopup::confirmSelection()"
    settings = "PersistableStore<CrossPointSettings>::getInstance()"
    edges = [call_edge(leaf, buttons), call_edge(buttons, confirm),
             call_edge(leaf, confirm), call_edge(leaf, settings)]
    assert [(e["caller_frame"], e["callee"]["frame"]) for e in edges] == [
        (96, 16), (16, 48), (96, 48), (96, 32)
    ]
    return buttons, edges


SESSION = "<xp_ffi::app::epub::EpubSession>::"
CHILD = "<xp_ffi::app::epub::children::owned::ChildTarget>::"
DEFINITION = "<xp_ffi::app::epub::children::definition_owned::DefinitionSession>::"
PARSE = "<xp_ffi::app::epub::section_owner::definition::Services>::parse"
LOG = "xp_ffi::app::epub::book_owner::log::"
CLIP = "<xp_ffi::app::clippings_native::Native as xp_ffi::app::clippings::io::Io>::log"
ERROR = "<xp_ffi::app::clippings::Store<xp_ffi::app::clippings_native::Native, 16>>::error"


def loading_lock(body, calls, call_edge):
    # book_render.rs:213–217 reads the model before and inside the href visit.
    # Runtime.model_lock and model_unlock use slots 116 and 120 (epub/mod.rs:295–304).
    assert [c["name"] for c in calls] == [
        SESSION + "book", "indirect", "indirect",
        "<xp_ffi::app::epub::book_owner::ReaderBook>::spine_href", "indirect", "indirect",
        "core::option::unwrap_failed",
    ]
    sites = re.findall(r"lw\s+a0,(\d+)\(a0\)\n(\w+):[^\n]*jalr\s+a0\b", body)
    assert sites == [("116", calls[1]["pc"]), ("120", calls[2]["pc"]),
                     ("116", calls[4]["pc"]), ("120", calls[5]["pc"])]
    bindings = [call_edge(platform_names.MODEL_LOCK, "vPortEnterCritical"),
                call_edge(platform_names.MODEL_UNLOCK, "vPortExitCritical")]
    assert all(e["caller_frame"] == 0 and e["callee"]["frame"] == 16 for e in bindings)
    return dict(sites=sites, bindings=bindings)


def model_sites(owner, block, call_edge, locks, unlocks):
    # ModelCell::with now uses crust_platform::model_lock and ModelGuard::drop.
    # Count the direct sites too, including the shared tail unlock in exit.
    for name, count in [(platform_names.MODEL_LOCK, locks), (platform_names.MODEL_UNLOCK, unlocks)]:
        edge = call_edge(owner, name)["callee"]
        assert edge["frame"] == 0
        target = int(edge["target"], 16)
        sites = re.findall(rf"\b(?:jalr?|jr?)\s+[^\n]*?\b{target:x} <{name}>$", block, re.M)
        assert len(sites) == count, (owner, name, sites)


def logs(spec, functions, blocks, call_edge):
    # epub/logging.rs:6–15 and net_log.rs:903. Only severity 0 is removed
    # at level 1. Verify each surviving owner and the absence of the debug
    # dispatch, and retain all labels and the removed suffixes as evidence.
    debug = {
        SESSION + "book_format_log": {SESSION + "book_loading_log": (32, None)},
        CHILD + "activity_log": {
            CHILD + "enter": (48, SESSION + "lock_resources"),
            CHILD + "exit": (368, SESSION + "check_resources"),
        },
        DEFINITION + "log_heap": {DEFINITION + "navigate": (96, "<xp_ffi::app::epub::abi::XpEpubLeaves>::font_release")},
        "xp_mode_scroll": {"xp_ffi::app::network_modes::input": (96, "<xp_ui::runtime::SceneGate>::input")},
    }
    removed = {}
    indirect_counts = {CHILD + "enter": 3, CHILD + "exit": 4,
                       DEFINITION + "navigate": 7, "xp_ffi::app::network_modes::input": 11}
    guards = {CHILD + "enter": (1, 1), CHILD + "exit": (8, 7), DEFINITION + "navigate": (2, 2)}
    formatted = LOG + "formatted"
    for label, row in spec["routes"].items():
        path = row["segments"]
        for i, name in enumerate(path):
            a = path[i-1]
            if name in debug or (name == LOG + "message" and a == PARSE):
                # definition.rs:216 measures parse time at severity zero.
                frame, child = (32, "<xp_layout::chapter::State>::finish_assembly") if a == PARSE else debug[name][a]
                assert name not in functions and functions[a]["frame"] == frame
                assert not re.search(r"<logPrintf\(|<" + re.escape(formatted) + ">", blocks[a])
                if a == PARSE:
                    # Only the error branch still reads the logger. The two
                    # remaining indirect calls are clock samples, slot 7.
                    assert re.findall(r"lw\s+\w+,(184|188)\(\w+\)", blocks[a]) == ["184", "188"]
                    assert len(re.findall(r"lw\s+a0,28\(a0\)\n\w+:[^\n]*jalr\s+a0", blocks[a])) == 2
                    assert sum(c["name"] == "indirect" for c in functions[a]["calls"]) == 2
                    call_edge(a, "xp_ffi::app::epub::section_owner::diagnostics::parse_error")
                else:
                    assert not re.search(r"lw\s+\w+,(184|188)\(\w+\)", blocks[a])
                    if child:
                        sites = re.findall(r"\b(?:jalr|jr)\s+\w+$", blocks[a], re.M)
                        assert len(sites) == indirect_counts[a]
                        if a in guards:
                            model_sites(a, blocks[a], call_edge, *guards[a])
                        if a == CHILD + "enter":
                            assert call_edge(a, platform_names.BUFFER_ALLOCATE)["callee"]["frame"] == 16
                        if a == CHILD + "exit":
                            # Option<Buffer> shares the GrayPlan drop glue on this link.
                            drop = "core::ptr::drop_glue::<core::option::Option<xp_ffi::page_render::gray::GrayPlan>>"
                            assert call_edge(a, drop)["callee"]["op"] == "tail"
                            assert call_edge(drop, platform_names.BUFFER_DROP)["callee"]["op"] == "tail"
                if child:
                    site = call_edge(a, child)
                else:
                    site = loading_lock(blocks[a], functions[a]["calls"], call_edge)
                    # The two sibling critical sections have equal entry cost.
                    row["allowance"] = ["vPortEnterCritical"]
                removed[label] = dict(before=path[i:], site=site)
                del path[i:]
                break
            if name in (CLIP, LOG + "message", LOG + "with_bytes"):
                j = path.index(formatted, i)
                assert all(n not in functions for n in path[i:j])
                if name == CLIP:
                    # The error wrapper also survives under the storage and
                    # sync owners. Keep its deeper alternative on persist.
                    incoming = call_edge(a, ERROR)
                    assert incoming["callee"]["frame"] == 32
                    site = [incoming, clipping_error(ERROR, path[i:j+1], blocks, call_edge)]
                    path[i:j] = [ERROR]
                else:
                    assert a in ("xp_dictionary_html_pages", "xp_ffi::app::epub::section_owner::diagnostics::parse_error")
                    assert path[i:j] in ([LOG + "with_bytes"], [LOG + "message", LOG + "with_bytes"])
                    site = call_edge(a, formatted)
                    assert site["caller_frame"] == 48 and site["callee"]["frame"] == 304
                    del path[i:j]
                removed[label] = dict(owner=a, site=site)
                break
    return removed


def mutex(spec, functions, call_edge):
    # The PersistableStoreBase constructor folds into the singleton.
    # getInstance (32) calls the gthread helper (0), which tails to
    # pthread_mutex_init (16). Several callers now also retain getInstance.
    store = "PersistableStore<CrossPointSettings>::getInstance()"
    helper, = [n for n in functions if n.startswith("__gthread_mutex_init_function(unsigned long*)")]
    init = "pthread_mutex_init"
    through = {"xp_settings_record": 16, "xp_settings_save_begin": 32,
               "rustAppResources(GfxRenderer&, MappedInputManager&)::{lambda()#1}::_FUN()": 32}
    sites = {}
    for label, row in spec["routes"].items():
        path = row["segments"]
        if init not in path:
            continue
        i = path.index(init)
        owner = path[i-1]
        before = [] if owner == store else [call_edge(owner, store)]
        if before:
            assert before[0]["caller_frame"] == through[owner]
        edge, tail = call_edge(store, helper), call_edge(helper, init)
        assert (edge["caller_frame"], edge["callee"]["frame"]) == (32, 0)
        assert (tail["callee"]["op"], tail["callee"]["frame"]) == ("tail", 16)
        sites[label] = [*before, edge, tail]
        path[i:i] = [store, helper] if before else [helper]
    return sites


def clones(spec, functions, call_edge):
    # LTO leaves a private C symbol (not a C++ [clone ...] suffix).
    # Require all eight calls from the 64 B owner to the same 0 B leaf.
    owner = "wc_AesCbcDecrypt"
    leaf = "ByteReverseWord32"
    target, = [n for n in functions if re.fullmatch(leaf + r"(?:\.lto_priv\.\d+)+", n)]
    calls = [c for c in functions[owner]["calls"] if c["name"].startswith(leaf)]
    assert [(c["name"], c["frame"]) for c in calls] == [(target, 0)] * 8
    assert functions[owner]["frame"] == 64
    # Both IDF wrappers abort as in default. Resolve the linked wrappers
    # *before* DWARF lookup: the replaced symbols have no inline trace.
    sites = {}
    for row in spec["routes"].values():
        path = row["segments"]
        if path[-1] == leaf:
            assert path[-2] == owner
            path[-1] = target
        for sym in ("__cxa_throw", "__cxa_allocate_exception"):
            if sym in path:
                caller = path[path.index(sym)-1]
                edge = call_edge(caller, "__wrap_" + sym)
                assert edge["caller_frame"] == (16 if caller == "__gnu_cxx::__mutex::lock()" else 32)
                assert edge["callee"]["frame"] == 16
                sites[caller + "/" + sym] = edge
    return dict(private_leaf=calls, exceptions=sites)


def release_edges(spec, functions, blocks, leaves, att, call_edge, work):
    """Qualify the release expansions before linked.routes prices each edge."""
    import json
    from linked import _elf_words
    from pathlib import Path

    dispatch = json.loads(Path(__file__).with_name("data").joinpath("dispatch.json").read_text())
    image = (work / "firmware.elf").read_bytes()
    symbols = (work / "symbols.txt").read_text()
    addresses = {int(v["address"], 16): k for k, v in functions.items()}
    evidence = {}
    inserts = {}

    def shape(path, frames):
        assert [functions[x]["frame"] for x in path] == frames, path
        return [call_edge(a, b) for a, b in zip(path, path[1:])]

    def expand(path, frames):
        key = (path[0], path[-1])
        evidence[str(key)] = shape(path, frames)
        inserts[key] = path[1:-1]

    # _M_mutate retains _M_create and _S_allocate, _M_dispose retains
    # _M_destroy, even on paths not originating in the KO store.
    string = "std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >::"
    expand([string + "_M_mutate(unsigned int, unsigned int, char const*, unsigned int)",
            string + "_M_create(unsigned int&, unsigned int)",
            string + "_S_allocate(std::allocator<char>&, unsigned int)", "operator new(unsigned int)"],
           [48, 16, 16, 16])
    expand([string + "_M_dispose()", string + "_M_destroy(unsigned int)", "operator delete(void*, unsigned int)"],
           [16, 0, 0])
    stream = "<xp_ffi::app::epub::book_owner::items::Items>::stream"
    # book_owner/txt.rs keeps the conversion buffers in a separate frame.
    txt = "xp_ffi::app::epub::book_owner::txt::stream"
    expand([stream, stream + "_reserved", txt, LOG + "formatted"], [0, 144, 128, 304])
    # KeyboardEntryActivity.cpp:21. Follow both renderer calls on refusal.
    expand(["KeyboardHardware::~KeyboardHardware()", "GfxRenderer::forgetPresentation(PresentationSource const*) const",
            "GfxRenderer::publishPresentation(PresentationSource const*) const", "OwnedPresentation::release()"],
           [16, 16, 16, 16])

    def callback(a, b, path, frames, pattern):
        # Preserve the logical source binding across a retained helper.
        old, = [e for e in att["edges"] if e["caller"] == a and e["callee"] == b]
        site = re.search(pattern, blocks[path[-1]], re.S)
        assert site, path
        evidence[a] = dict(path=shape(path, frames), site=site[0], target=b)
        inserts[a, b] = path[1:]
        att["edges"].append(dict(old, caller=path[-1], via=a))

    # The same FileSlot writer owns all three dispatches. Its offset 96
    # is file_write (slot 24) of the linked EPUB table.
    write, = [x for x in leaves if x["field"] == "file_write"]
    assert write["index"] == 24 and write["fixed_frame"] == 0
    thunk = write["function"]
    file = "<xp_ffi::app::epub::book_owner::writer::io::FileSlot>::"
    section = "<xp_ffi::app::epub::section_owner::owner::ReaderSection>::start::write"
    cache = "<xp_ffi::app::epub::section_owner::file::CacheFile as xp_ffi::section_cache::Writer>::write"
    outline, = re.findall(r"\bj\s+\w+ <(OUTLINED_FUNCTION_\d+)>", blocks[section])
    for path, frames in [([file + "ops::write", file + "write"], [0, 16]),
                         ([section, outline, file + "write"], [0, 16, 16]),
                         ([cache + "_value", cache, file + "write"], [160, 16, 16])]:
        callback(path[0], thunk, path, frames, r"lw\s+a3,96\(a3\)\n\w+:[^\n]*jalr\s+a3\b")

    # clippings/sync.rs:105 and native.rs:78. The shared seek body is
    # passed the truncate slot (+12) as a0 and dispatches via s0.
    queue = ERROR.removesuffix("error") + "queue_remove"
    seek = "<xp_ffi::app::clippings_native::Handle as xp_ffi::app::clippings::io::File>::seek"
    truncate, = [n for n in functions if n.startswith("CLIPPING_PHYSICAL::{lambda(void*, unsigned long)#2}::_FUN")]
    assert re.search(r"lw\s+a0,12\(a0\)\n[^\n]*mv\s+a2,\w+\n[^\n]*<" + re.escape(seek) + ">", blocks[queue])
    callback(queue, truncate, [queue, seek], [64, 16], r"mv\s+s0,a0\n.*?jalr\s+s0\b")

    def slot(a, table, index, pattern, frames):
        # Only the same registered lambda parameter list is allowed.
        # Verify its actual table word, not a demangler ordinal.
        addr, = re.findall(rf"^(\w+) \w+ [Rr] {table}$", symbols, re.M)
        pc, = _elf_words(image, int(addr, 16) + index * 4, 1)
        b = addresses[pc]
        assert b.startswith(table + "::{lambda(")
        signature = b.split("#")[0]
        logical, = [n for n in dispatch[a]["targets"] if n.split("#")[0] == signature]
        assert [functions[n]["frame"] for n in (a, b)] == frames
        site = re.search(pattern, blocks[a], re.S)
        assert site, a
        edge, = [e for e in att["edges"] if e["caller"] == a and e["callee"] == b]
        edge["logical_target"] = logical
        evidence[a] = dict(table=table, slot=index, target=b, address=hex(pc), site=site[0])
        return b

    # definition_plain.rs:131 calls ops.append. The joined build keeps
    # the base in a0 instead of s6. Slot, target and both frames agree.
    slot("xp_ffi::app::epub::children::definition_plain::prepare", "XP_DEFINITION_STORAGE", 3,
         r"addi\s+(s6|a0),\1,[^\n]*<XP_DEFINITION_STORAGE>\n[^\n]*lw\s+a5,12\(\1\)"
         r"(?:\n[^\n]*){6}\n[^\n]*jalr\s+a5\b", [432, 64])
    slot("xp_ffi::app::epub::section_owner::definition::append_page", "XP_HTML_STORAGE", 5,
         r"lw\s+a4,[^\n]*<XP_HTML_STORAGE\+0x14>.*?jalr\s+a4\b", [64, 48])
    slot("<xp_ffi::app::catalog::opds::Opds>::passphrase_entered", "XP_OPDS_BROWSER", 0,
         r"lw\s+a3,[^\n]*<XP_OPDS_BROWSER>.*?jalr\s+a3\b", [352, 80])
    assert re.search(r"<XP_HTML_STORAGE>\n[^\n]*lw\s+a3,4\(s6\)", blocks["xp_dictionary_html_pages"])
    html = slot("<xp_ffi::dictionary::html::Writer>::flush", "XP_HTML_STORAGE", 1,
                r"lw\s+a3,0\(a0\).*?jalr\s+a3\b", [16, 0])
    assert re.search(r"lw\s+a5,12\(a5\)\n[^\n]*jr\s+a5\b", blocks[thunk])
    evidence[html] = shape([html, thunk], [0, 0])
    inserts[html, "HalFile::write(unsigned char const*, unsigned int)"] = [thunk]

    # Only debug branches disappear. Keep the release sibling paths
    # (definition_navigation.rs:45, progress_mapping/diagnostics.rs:35,
    # bookmark_actions.rs:275). Charge the retained calls as usual.
    progress, = [n for n in functions if n.startswith("xp_ffi::app::epub::progress_mapping::diagnostics::emit::<")]
    bookmarks = "<xp_ffi::app::epub::children::bookmark_owned::Bookmarks>::"
    logger, = [x["function"] for x in leaves if x["index"] == 46]
    debug = {
        ("<xp_ffi::app::App>::definition_exit", logger):
            (0, "<xp_ffi::app::epub::abi::XpEpubLeaves>::font_release"),
        (progress, "core::fmt::write"): (272, "xp_ffi::app::epub::book_owner::package::diagnostics::xml_error"),
        (bookmarks + "input_bookmarks", "core::fmt::write"): ((112, 128), bookmarks + "show_options"),
    }
    seen = set()
    for label, row in spec["routes"].items():
        path = row["segments"]
        for i in range(len(path)-1, 0, -1):
            a, b = path[i-1:i+1]
            if (a, b) in inserts:
                seen.add((a, b))
                path[i:i] = inserts[a, b]
            if (a, b) in debug:
                seen.add((a, b))
                frame, target = debug[a, b]
                allowed = frame if isinstance(frame, tuple) else (frame,)
                assert functions[a]["frame"] in allowed and f"<{b}>" not in blocks[a]
                if b == logger:
                    assert not re.search(r"\b(?:jr|jalr)\s+\w+$", blocks[a], re.M)
                else:
                    assert i == len(path)-1
                    sites = re.findall(r"\b(?:jalr|jr)\s+\w+$", blocks[a], re.M)
                    assert len(sites) == (1 if a == progress else 3)
                    if a == bookmarks + "input_bookmarks":
                        model_sites(a, blocks[a], call_edge, 5, 5)
                evidence[label] = dict(removed=path[i:], retained=call_edge(a, target))
                path[i:] = [target]
    assert seen == inserts.keys() | debug.keys(), (inserts.keys() | debug.keys()) - seen
    return evidence


# The progress callback is synchronous. Prepare sets DOWNLOADING before
# send (shell/transfer.rs:42–45,76,99 and catalog/network.rs:140–148).
# On touch release shell.rs:776–788 calls route, then apply. State::update
# returns CancelTransfer or no action (catalog/state.rs:207–215,248–249,
# 169–179). driver.rs:144–175 supplies Tap for cancellation. Only Retry
# calls check_wifi (shell.rs:916–917). Line numbers refer to step 54.
TRANSFER_SOURCES = {
    "xp-ui/src/catalog/driver.rs": "54a9744d9b36df4219b49f69d55d81679d21dd1772f25bd46d73d4b2ef91e298",
    "xp-ui/src/catalog/state.rs": "f20f38ee09af779e949874e30a5e66aa7905dbbefbeba6922ec403aa3082f1c4",
    "xp-ui/src/catalog/network.rs": "abf3603970448cb3eb91c4098dc43e9094db84fc2e14405d47c9c6fd8bc6e4e3",
    "xp-ffi/src/app/catalog/shell/transfer.rs": "e1e58b88092b72a4fe3f8945b31a817e6ebc756db9a09005798ddf02e2f8741c",
}
SHELL = "xp-ffi/src/app/catalog/shell.rs"
FEEDBACK = "(anonymous namespace)::appRuntime()::{lambda(unsigned char)#3}::_FUN(unsigned char)"


def downloading_actions(root):
    from hashlib import sha256
    from linked import digest, require

    for path, expected in TRANSFER_SOURCES.items():
        require(digest(root / path) == expected, f"Review DOWNLOADING actions in {path}")
    shell = (root / SHELL).read_text()
    body = shell[shell.index("    fn progress("):shell.index("    /// Render-task text lookup")]
    require(sha256(body.encode()).hexdigest() in {
        "9cf2034ac12005939701c58d7ccb9d0138bc121ddb221b8bc15dd6bbd00b2175",  # step 53
        "e68377b3793704a763b42b2a23e9b98f2e890d8c2975683cbe94394ecaab64a6",  # step 54
    }, f"Review progress through apply in {SHELL}")
    return ("None", "CancelTransfer")


def apply_paths(actions, owner, deepest, weight):
    # No call follows the cancellation store. Charge its preceding Tap.
    targets = {"None": (), "CancelTransfer": (FEEDBACK,), "Retry": (owner + "check_wifi",)}
    children = (deepest(child) for action in actions for child in targets[action])
    apply = owner + "apply"
    return {apply: [apply, *max(children, key=weight, default=[])]}


def download_progress(owner, progress, image, blocks, functions, symbols):
    from pathlib import Path
    from linked import _elf_words

    actions = downloading_actions(Path(__file__).resolve().parents[2] / "rust/crates")
    route, apply = owner + "route", owner + "apply"
    assert all(any(e["name"] == b for e in functions[a]["calls"]) for a, b in
               [(progress, route), (route, apply)])
    assert [functions[n]["frame"] for n in (progress, route, apply, FEEDBACK)] == [96, 96, 64, 16]
    code = blocks[apply]
    tap = re.search(r"lw\s+a1,68\(a0\)\n[^\n]*li\s+a0,0\n[^\n]*jalr\s+a1\b", code)
    assert tap
    runtime, = [int(line.split()[0], 16) for line in symbols
                if line.endswith(" (anonymous namespace)::appRuntime()::runtime")]
    assert _elf_words(image, runtime + 68, 1) == [int(functions[FEEDBACK]["address"], 16)]
    table = re.search(r"li\s+a0,7\n[^\n]*bltu\s+a0,a2,.*?addi\s+a1,a1,[-0-9]+ # (\w+) "
                      r"[^\n]*\n[^\n]*add\s+a0,a0,a1\n[^\n]*lw\s+a0,0\(a0\)\n[^\n]*jr\s+a0", code, re.S)
    assert table
    slots = _elf_words(image, int(table[1], 16), 8)
    # Step 53 jumps to check_wifi at 42164720, step 54 calls at 42164730.
    # Action 7 stores true, then joins the same return as action 0.
    retry = re.search(rf"^{slots[5]:x}:.*?li\s+a1,1\n(?:[^\n]*\n){{1,2}}[^\n]*\bj(?:al)?\s+\w+ <"
                      + re.escape(owner + "check_wifi") + ">", code, re.M)
    cancel = re.search(rf"^{slots[7]:x}:.*li\s+a0,1\n[^\n]*sb\s+a0,166[34]\(s2\)\n[^\n]*j\s+{slots[0]:x}\b",
                       code, re.M)
    done = re.search(rf"^{slots[0]:x}:.*jal\s+t0,\w+ <(OUTLINED_FUNCTION_\d+)>\n"
                     r"[^\n]*addi\s+sp,sp,64\n[^\n]*ret\b", code, re.M)
    assert retry and cancel and done and functions[done[1]]["frame"] == 0
    return dict(actions=actions, tap=tap[0], retry=retry[0], cancel=cancel[0], slots=slots)
