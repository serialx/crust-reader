"""Bind changed dictionary call edges against this ELF, without editing the ledger."""

import json
import re
from pathlib import Path


PLAIN_PREPARE = "xp_ffi::app::epub::children::definition_plain::prepare"


def rebind(spec, calls, source_attestations, output):
    by_name = {row["name"]: row for row in calls}
    original = json.loads(source_attestations.read_text())
    edges = original["edges"]
    carried = {(edge["caller"], edge["callee"]): edge for edge in edges}
    changes = []

    def attest(caller, callee, source, mechanism):
        key = caller, callee
        if key in carried:
            return
        evidence = dict(
            caller=caller, callee=callee, kind="current typed callback", source=source, mechanism=mechanism
        )
        edges.append(evidence)
        carried[key] = evidence

    lto = any("[clone .lto_priv." in name for name in by_name)

    # Replay the frozen native paths before rebinding the Rust-owned steps.
    rust_lookup = "xp_ffi::dictionary::lookup::find::combine" in by_name

    def current(old):
        if old in by_name:
            return old
        # Protection is rebound after checking the original route patches.
        if "StableOwner<" in old and "DefinitionSession> as core::ops::drop" in old:
            new = "core::ptr::drop_glue::<xp_ffi::app::epub::children::definition_owned::DefinitionOwner>"
        elif "buildDictionaryHtmlPages(GfxRenderer&, " in old:
            new = old.replace(
                "buildDictionaryHtmlPages(GfxRenderer&, std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> > const&",
                "buildDictionaryHtmlPages(GfxRenderer&, std::basic_string_view<char, std::char_traits<char> >",
            )
        elif old.startswith(("htmlToPlainText(", "(anonymous namespace)::writeNormalizedXhtml(")):
            new = old.replace(
                "std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> > const&",
                "std::basic_string_view<char, std::char_traits<char> >",
                1,
            )
        elif old.startswith("Dictionary::readDefinition("):
            new = old.replace(
                "Dictionary::LookupResult*, bool)", "Dictionary::LookupResult*, bool, bool*)", 1
            )
        elif old.startswith("Dictionary::lookup(") and old.endswith("::_FUN(void*, unsigned int, bool)"):
            new = old.replace("void*, unsigned int, bool)", "void*, unsigned int, bool, unsigned int*)")
        elif old.startswith("(anonymous namespace)::readIfoFacts("):
            new = "xp_dictionary_ifo"
        elif old.startswith("Dictionary::lookup("):
            new = old
        else:
            return old
        if new.startswith(("Dictionary::readDefinition(", "Dictionary::lookup(")):
            new = new.replace(
                "std::__cxx11::basic_string<char, std::char_traits<char>, std::allocator<char> >&",
                "DictionaryBuffer&",
                1,
            )
        # A missing native frame must still be proved at its call site by linked.routes.
        if "xp_dictionary_html_pages" in by_name and any(token in new for token in (
            "buildDictionaryHtmlPages(", "(anonymous namespace)::writeNormalizedXhtml("
        )):
            # Replay the frozen path until rebind_html replaces the native driver.
            return new
        if not lto and not (rust_lookup and new.startswith(("Dictionary::readDefinition(", "Dictionary::lookup("))):
            assert new in by_name, (old, new)
        return new

    combine = "xp_ffi::dictionary::lookup::xp_dictionary_lookup::combine"
    header = "<xp_ffi::app::epub::children::definition_owned::DefinitionSession>::input_header"
    read_file = "dictionaryFile(HalFile&)::{lambda(void*, unsigned char*, unsigned int)#1}::_FUN(void*, unsigned char*, unsigned int)"
    for name, route in spec["routes"].items():
        old_route = route["segments"]
        new_route = []
        for old in old_route:
            new = current(old)
            if new_route:
                before = new_route[-1]
                if before.startswith("DefinitionPayload::drawBody(") and new.startswith(
                    "GfxRenderer::drawText("
                ):
                    plain = "DefinitionPayload::drawPlainBody(GfxRenderer const&, DefinitionPayload::Slot const&, int, int, int, int)"
                    # Replay x3-default.patch before the audit binds the Rust body paths.
                    new_route.append(plain)
                if (
                    before.startswith("DefinitionPayload::prepareDefinition(")
                    and new == "xp_font_cache_release"
                ):
                    fallback = (
                        "DefinitionPayload::convertHtmlToPlain(GfxRenderer const&, DefinitionPayload::Slot&)"
                    )
                    # Replay the frozen fallback before rebind_plain selects the linked path.
                    if fallback in by_name or lto or PLAIN_PREPARE in by_name:
                        new_route.append(fallback)
                if before == "xp_dictionary_ifo" and new == "HalFile::read(void*, unsigned int)":
                    assert read_file in by_name
                    new_route.append(read_file)
                    attest(
                        before,
                        read_file,
                        "src/util/Dictionary.cpp:43-48 and src/util/DictionaryIo.h:5-10; rust/crates/xp-ffi/src/dictionary/engine.rs",
                        "The full IFO scanner uses the XpDictionaryFile read callback, whose native body forwards to HalFile::read.",
                    )
                if (
                    before == "xp_dictionary_lookup"
                    and new.startswith("Dictionary::lookup(")
                    and (combine in by_name or rust_lookup)
                ):
                    new_route.append(combine)
                    attest(
                        combine,
                        new,
                        "rust/crates/xp-ffi/src/dictionary/lookup.rs:148-242; src/util/Dictionary.cpp",
                        "The multi-entry lookup dispatches the same immutable Definition read callback inside combine. Charge that frame for the longer path.",
                    )
                if (
                    before.endswith("DefinitionSession>::input")
                    and "lambda(XpUiDefinitionLayout*, long, long)" in new
                    and header in by_name
                ):
                    new_route.append(header)
                    attest(
                        header,
                        new,
                        "rust/crates/xp-ffi/src/app/epub/children/definition_input.rs:10-16; src/activities/reader/RustEpubResources.cpp",
                        "The header sampler makes the same DefinitionPhysical layout call. Charge the sampler and native layout frames.",
                    )
            new_route.append(new)
        if new_route != old_route:
            changes.append(dict(route=name, before=old_route, after=new_route))
            route["segments"] = new_route
        for old_caller, old_callee in zip(old_route, old_route[1:]):
            prior = carried.get((old_caller, old_callee))
            if prior is None:
                continue
            caller, callee = current(old_caller), current(old_callee)
            if (caller, callee) != (old_caller, old_callee) and (caller, callee) not in carried:
                # An old callback may keep its target through signature or inline ownership changes.
                # Direct calls are independently verified by the linked auditor.
                if not (caller == "xp_dictionary_lookup" and combine in new_route):
                    attest(
                        caller,
                        callee,
                        prior.get("source") or prior["prior"],
                        "The same callback binding is emitted at the adjusted source or ABI boundary.",
                    )
    (output / "dictionary-route-rebindings.json").write_text(json.dumps(changes, indent=2) + "\n")
    attestations = output / "attestations-dictionary.json"
    attestations.write_text(json.dumps(original, indent=2) + "\n")
    return attestations


def rebind_lookup(spec, leaves, by_name, att):
    """Charge request creation and direct engine calls as separate paths."""
    fields = {
        "open": ("child_lookup_open", 82),
        "index": ("child_lookup_index", 83),
        "find": ("child_lookup_find", 84),
        "payloadFind": ("child_definition_payload_find", 93),
    }
    slots = {}
    for name, (field, index) in fields.items():
        leaf, = [row for row in leaves if row["field"] == field]
        assert leaf["index"] == index and leaf["function"].startswith(f"readerLookup::{name}(")
        slots[name] = leaf["function"]

    sidecar = "xp_ffi::dictionary::lifecycle::sidecar"
    lookup = "xp_ffi::dictionary::lookup::"
    bindings = json.loads((Path(__file__).parent / "data/sync-bindings.json").read_text())
    callbacks = [edge for edge in bindings if edge["caller"] in
                 ("xp_dictionary_open", "xp_dictionary_definition", sidecar)]
    att["edges"].extend(callbacks)

    def target(caller, signature):
        function, = [edge["callee"] for edge in callbacks if edge["caller"] == caller
                     and edge["callee"].endswith("::_FUN(" + signature + ")")]
        assert function in by_name
        return function

    changes = {}
    for label, row in spec["routes"].items():
        steps = row["segments"]
        for i, step in enumerate(steps):
            if step.startswith("readerLookup::") and step.split("::")[1].split("(")[0] in fields:
                break
        else:
            continue
        old = steps.copy()
        if i + 1 == len(steps):
            name = step.split("::")[1].split("(")[0]
            steps[i] = slots[name]
            att["edges"].append(dict(
                caller=steps[i-1], callee=steps[i], kind="linked EPUB dictionary request",
                source="src/activities/reader/RustReaderLookup.cpp",
                mechanism=f"EPUB slot {fields[name][1]} returns borrowed resources before the engine runs.",
            ))
        elif "xp_dictionary_index" in steps:
            end = next(j for j, s in enumerate(steps) if s.startswith("Dictionary::buildSidecar("))
            # Keep separate initialization and completion log paths.
            start = label.split("--")[0].endswith(("-1", "-7", "-3"))
            signature = "void*, unsigned char**, unsigned int*" if start else "void*, unsigned char, XpDictionaryScan const*"
            steps[i:end+1] = ["xp_dictionary_index", sidecar, target(sidecar, signature)]
        elif "xp_dictionary_open" in steps:
            end = steps.index("xp_dictionary_open") + 2
            path = ["xp_dictionary_open"]
            if steps[end] != "xp_dictionary_ifo":
                assert steps[end].startswith("operator new(")
                path.append(target("xp_dictionary_open", "void*"))
            steps[i:end] = path
        else:
            assert "xp_dictionary_lookup" in steps
            definition = "xp_dictionary_definition"
            end = steps.index(definition) + 2
            path = ["xp_dictionary_lookup", lookup + "find::combine", lookup + "read", definition]
            if steps[end].startswith("DictZip::extractEntry("):
                path.extend([target(definition, "void*, XpDictionaryZip*"),
                             "DictZip::openInput(char const*, HalFile&, HalFile&, XpDictionaryZip*)"])
                end += 1
            else:
                assert steps[end].startswith("logPrintf(")
                path.append(target(definition, "void*, unsigned char"))
            steps[i:end] = path
        changes[label] = dict(before=old, after=steps)
    return changes


FONT_RELEASE = "<xp_ffi::app::epub::abi::XpEpubLeaves>::font_release"
FONT_WRAPPER = "xp_ffi::font_runtime::release"
FONT_PRESENTATION = "xp_ffi::font_runtime::presentation::release"
FONT_RELEASE_NOW = "xp_ffi::font_runtime::release_now"


def rebind_plain(spec, by_name, att, instruction_edge, blocks):
    """After replaying the historical patch, split plain paths from the styled leaf."""
    plain = PLAIN_PREPARE
    if plain not in by_name:
        return {}
    # Initial reservation and doubling can reach the same low-heap log. Charge
    # the larger native frame and require both calls to remain linked.
    reserve, = [n for n in by_name if n.startswith("DefinitionPayload::reserveLines(")]
    callbacks = [n for n in by_name if n.startswith("XP_DEFINITION_STORAGE::") and
                 any(call["name"] == reserve for call in by_name[n]["calls"])]
    assert len(callbacks) == 2, callbacks
    for callback in callbacks:
        att["edges"].append(dict(
            caller=plain, callee=callback, kind="plain definition line storage",
            source="src/activities/reader/DefinitionPayload.cpp XP_DEFINITION_STORAGE",
            mechanism="Only begin and append call reserveLines. Charge the larger of their two frames.",
        ))
    proof = {"reserve": [instruction_edge(n, reserve) for n in callbacks]}
    largest = max(callbacks, key=lambda n: by_name[n]["frame"])
    for label, row in spec["routes"].items():
        steps = row["segments"]
        for i, step in enumerate(steps):
            if step.startswith(("DefinitionPayload::wrapText(", "DefinitionPayload::convertHtmlToPlain(")):
                break
        else:
            continue
        assert steps[i - 3].endswith("DefinitionSession>::prepare")
        path = [plain]
        if steps[i + 1] == "xp_font_cache_release":
            path.append(FONT_RELEASE)
            end = i + 2
            linked = blocks[FONT_RELEASE]
            if steps[end:end + 1] == [FONT_WRAPPER] and f"<{FONT_WRAPPER}>" not in linked:
                # LTO can fold the wrapper into this caller and keep it for others.
                folded = [FONT_PRESENTATION, FONT_RELEASE_NOW]
                chain = [FONT_RELEASE, *folded, steps[end + 1]]
                for edge in zip(chain, chain[1:]):
                    instruction_edge(*edge)
                path.extend(folded)
                end += 1
        elif steps[i + 1] == reserve:
            path.append(largest)
            end = i + 1
        elif steps[i + 1].startswith("GfxRenderer::ensureSdCardFontReady("):
            assert steps[i + 2] == "xp_sd_font_prepare"
            path.append("xp_sd_font_prepare_spans")
            end = i + 3
        else:
            assert steps[i + 3] == "xp_native_advance"
            # The over-wide token walk may inline one call and outline the others.
            for edge in by_name[plain]["calls"]:
                measure = edge["name"]
                if measure.startswith(plain + "::{closure#"):
                    path.append(measure)
                    advance = steps[i + 4]
                    if f"<{advance}>" not in blocks[measure]:
                        # LLVM may share the final jump with selection metrics.
                        helper, = [n for n in re.findall(r"<(OUTLINED_FUNCTION_\d+)>", blocks[measure])
                                   if f"<{advance}>" in blocks[n]]
                        instruction_edge(measure, helper)
                        path.append(helper)
                    instruction_edge(path[-1], advance)
                    break
            end = i + 4
        proof[label] = dict(before=steps[i - 2:end], after=path)
        steps[i - 2:end] = path
    return proof


def rebind_selection(spec, by_name, instruction_edge):
    """Rebind the temporary page builder after replaying the frozen dictionary routes."""
    session = "<xp_ffi::app::epub::children::definition_owned::DefinitionSession>::"
    prepare = session + "build_selection"
    assert not any(n.startswith(("DefinitionPayload::buildPlainSelectionPages(",
                                 "DefinitionPayload::PlainSelectionLine::")) for n in by_name)
    module = "xp_ffi::app::epub::children::definition_selection::"
    build, = [n for n in by_name if n.startswith(module + "build::<")]
    append, = [n for n in by_name if n.startswith("<" + module + "Scratch>::append::<") and n.endswith(">")]
    measure = prepare + "::{closure#0}"
    glyph = "<xp_core::textm::native::Face as xp_core::textm::FontFace>::glyph"
    space = "xp_core::textm::space_width::<xp_core::textm::native::Face>"
    # Charge the deeper word/gap advance to every SD miss. Check the space fallback too.
    advance = [
        "<xp_core::textm::native::Engine>::advance",
        "<xp_core::textm::native::Engine>::visual_advance",
        "xp_core::textm::advance_pair::<xp_core::textm::native::Face, xp_core::textm::native::Codepoints, xp_core::bidi::is_transparent_mark>",
        "xp_core::textm::glyph_metrics::<xp_core::textm::native::Face>",
    ]
    assert sum(by_name[n]["frame"] for n in advance) >= by_name[space]["frame"]
    proof = {"space": [instruction_edge(measure, space), instruction_edge(space, glyph)]}
    for suffix in (2, 3, 4, 7, 8, 10):
        label = f"o4b-definition-loop-deep-{suffix}"
        chain = spec["routes"][label]["segments"]
        i = chain.index(session + "selection") + 1
        assert chain[i+1].startswith("DefinitionPayload::buildPlainSelectionPages(")
        path = [prepare, build]
        if suffix == 10:
            assert len(chain) == i+2
            end = len(chain)
        else:
            assert chain[i+4] == "xp_native_space" and chain[i+5] == glyph
            end = i+5
            path.extend([append, measure, *advance])
        proof[label] = dict(before=chain[i:end], after=path)
        chain[i:end] = path

    # The slot and the selection window now release the same checked Page array.
    handles, = [n for n in by_name if n.startswith("std::unique_ptr<std::unique_ptr<Page,")
                and n.endswith("::~unique_ptr()")]
    deleter, = [n for n in by_name if "std::default_delete<std::unique_ptr<Page," in n
                and ">::operator()<" in n and n.startswith("std::enable_if<")]
    for label, row in spec["routes"].items():
        chain = row["segments"]
        if label.endswith(("-definition-pop-html-pages", "-definition-home-html-pages")):
            i = next(i for i, n in enumerate(chain) if n.startswith("std::vector<std::unique_ptr<Page,"))
            assert chain[i+1] == "operator delete(void*, unsigned int)"
            path = [handles, deleter, "operator delete[](void*, unsigned int)", "operator delete[](void*)"]
            proof[label] = dict(before=chain[i:i+2], after=path)
            chain[i:i+2] = path
        elif label in ("d1-transfer-pages-release", "o5a-physical-9-popup_close"):
            # GCC may inline the element or vector destructor into its caller.
            i = next(i for i, n in enumerate(chain) if n.endswith(("::~unique_ptr()", "::~vector()")))
            if label == "o5a-physical-9-popup_close":
                # GCC can instead inline the popup destructor into the leaf
                # and keep the vector destructor out of line.
                leaf, popup, vector, release = chain[i-2:i+2]
                assert popup == "OptionPopup::~OptionPopup()"
                if not any(c["name"] == popup for c in by_name[leaf]["calls"]):
                    proof[label] = [instruction_edge(leaf, vector), instruction_edge(vector, release)]
                    chain.pop(i-1)
                    continue
            if any(c["name"] == chain[i] for c in by_name[chain[i-1]]["calls"]):
                continue
            proof[label] = instruction_edge(chain[i-1], chain[i+1])
            chain.pop(i)
    return proof


def rebind_html(spec, leaves, by_name, att, work, blocks):
    """Replay the frozen recipes up to prepare, then follow the linked fragment driver."""
    from linked import _elf_words

    entry = "xp_dictionary_html_pages"
    if entry not in by_name:
        return {}
    assert "xp_book_parse" not in by_name
    assert not any(n.startswith("DefinitionPayload::prepareDefinition(") for n in by_name)
    prefix = "xp_ffi::app::epub::section_owner::definition::"
    build = prefix + "build"
    parse = "<" + prefix + "Services>::parse"
    complete = "<" + prefix + "Services as xp_layout::chapter::backend::ReaderServices>::complete"
    leaf = {row["field"]: row["function"] for row in leaves if "function" in row}
    symbols = (work / "symbols.txt").read_text()
    address, size = re.findall(r"^(\w+) (\w+) [Rr] XP_HTML_STORAGE$", symbols, re.M)[0]
    assert int(size, 16) == 7 * 4
    table = _elf_words((work / "firmware.elf").read_bytes(), int(address, 16), 7)
    functions = {int(row["address"], 16): n for n, row in by_name.items()}
    storage = [functions[pc] for pc in table]
    source = "rust/crates/xp-ffi/src/app/epub/section_owner/definition.rs"
    changes = {"storage": storage}
    bindings = set()

    def bind(a, b):
        if (a, b) not in bindings:
            bindings.add((a, b))
            att["edges"].append(dict(
                caller=a, callee=b, kind="styled definition service", source=source,
                mechanism="Synchronous Chapter uses the definition service, its font metrics, XP_HTML_STORAGE and EPUB leaves.",
            ))

    file = "<xp_ffi::app::epub::book_owner::writer::io::FileSlot>::"
    input_type = "xp_ffi::app::epub::section_owner::input::Input"
    drop = " as core::ops::drop::Drop>::drop"
    services_drop = "<xp_ffi::app::stable_owner::StableOwner<" + prefix + "Services>" + drop
    service_frames = [services_drop]
    if services_drop not in by_name:
        service_frames = [
            "core::ptr::drop_glue::<xp_ffi::app::stable_owner::StableOwner<" + prefix + "Services>>",
            "core::ptr::drop_glue::<" + prefix + "Services>",
        ]
    input_drop = "<" + input_type + drop
    section = "core::ptr::drop_glue::<xp_ffi::app::epub::section_owner::services::BuildServices>"
    flush = "<xp_ffi::dictionary::html::Writer>::flush"
    log = "xp_ffi::app::epub::book_owner::log::"
    for operation, offset in (("read", 92), ("close", 100)):
        field = "file_" + operation
        slot, = [row for row in leaves if row["field"] == field]
        assert slot["index"] * 4 == offset
        call = re.search(rf"lw\s+(\w+),{offset}\(\w+\)(?: # [^\n]*)?\n(?:[^\n]*\n)?[^\n]*jalr\s+\1\b", blocks[file + operation])
        assert call, field
        changes[field] = dict(target=leaf[field], instructions=call[0])
    for label, row in spec["routes"].items():
        chain = row["segments"]
        # Sharing the input destructor outlined the close in the section driver too.
        if section in chain:
            j = chain.index(section) + 1
            if chain[j:j+1] == [leaf["file_close"]]:
                glue = "core::ptr::drop_glue::<" + input_type + ">"
                chain[j:j] = ([glue] if glue in by_name else []) + [input_drop, file + "close"]
        i = next((i for i, n in enumerate(chain) if n.startswith("DefinitionPayload::prepareDefinition(")), None)
        if i is None:
            continue
        assert chain[i-2].endswith("DefinitionSession>::prepare") and "XpDefinitionPayloadView" in chain[i-1]
        old = chain[i-1:]
        tail = chain[i+3:]
        path = [entry]
        if not tail:
            assert label == "d1-navigate-prepare"
        elif tail[0].startswith("HalStorage::open("):
            bind(entry, storage[0])
            path.extend([storage[0], *tail])
        elif tail[0] == "xp_dictionary_html":
            j = next(i for i, n in enumerate(tail) if "writeNormalizedXhtml" in n)
            bind(flush, storage[1])
            bind(storage[1], tail[j+1])
            path.extend([*tail[:j], flush, storage[1], *tail[j+1:]])
        else:
            assert tail[2] == "xp_book_parse"
            action = tail[3].split("::")[-1]
            rest = tail[4:]
            path.extend([build, parse])
            if rest[0].startswith("ChapterHtmlSlimParser::PolicyContext::operation"):
                if rest[1].startswith("HalFile::read"):
                    path.extend(["<" + input_type + ">::read", file + "read"])
                    target = leaf["file_read"]
                else:
                    assert rest[1] == "HalFile::close()"
                    if action == "abort":
                        path[-1:] = [*service_frames, input_drop]
                    path.append(file + "close")
                    target = leaf["file_close"]
                bind(path[-1], target)
                path.extend([target, *rest[1:]])
            elif rest[0].startswith("ChapterHtmlSlimParser::PolicyContext::diagnostic"):
                if action == "step":
                    path.append("xp_ffi::app::epub::section_owner::diagnostics::parse_error")
                else:
                    if action == "begin":
                        # Begin failure is reported by the outer owner after unwinding.
                        path = [entry]
                    path.append(log + "message")
                path.extend([log + "with_bytes", log + "formatted", leaf["log"], *rest[1:]])
            else:
                assert action in ("step", "finish")
                if "xp_sd_font_prepare_chapter" in rest:
                    j = rest.index("xp_sd_font_prepare_chapter")
                    assert rest[j+1] == "xp_sd_font_prepare_spans"
                    bind(rest[j-1], rest[j+1])
                    rest.pop(j)
                j = next((i for i, n in enumerate(rest) if n.startswith("ChapterPageAssembler::")), None)
                if j is not None:
                    bind(rest[j-1], complete)
                    append = prefix + "append_page"
                    bind(append, storage[5])
                    endpoint = next(i for i, n in enumerate(rest) if n.startswith(("operator new(", "logPrintf(")))
                    rest[j:endpoint] = [complete, append, storage[5], "HtmlPages::append(XpPageInfo const&, unsigned long)"]
                path.extend(rest)
        changes[label] = dict(before=old, after=path)
        chain[i-1:] = path
    return changes


def rebind_clip(spec, leaves, by_name, att, work):
    """Follow the definition's Rust selection child on both entry and input."""
    assert not any("ClipSelectionActivity" in n for n in by_name)
    native = "ClipSelectionActivity::"
    children = "xp_ffi::app::epub::children::"
    module = children + "clip::"
    clip = "<" + module + "Clip>::"
    extract = module + "words::extract"
    state = "<xp_ui::dictionary::selection::State>::"
    leaf = {v["field"]: v["function"] for v in leaves if "function" in v}
    error = "xp_selection_error"
    low = leaf["child_definition_heap"]
    assert any(edge["name"] == error for edge in by_name[clip + "apply"]["calls"])
    settings = "<xp_ffi::app::epub::abi::XpEpubLeaves>::settings"
    for caller, target in [
        (extract, leaf["child_definition_heap"]),
        (extract, leaf["log"]), (clip + "input", leaf["log"]), (clip + "input", leaf["popup_input"]),
        (clip + "apply", low),
    ]:
        att["edges"].append(dict(caller=caller, callee=target, kind="selection callback",
                                 source="children/clip.rs, clip/words.rs and epub/abi.rs",
                                 mechanism="ELF-checked EPUB leaf"))

    changes = {}
    render = spec["routes"]["d1-child-render-7"]["segments"]
    delivery = spec["routes"]["owned-menu-result-percent-allocation"]["segments"]
    deliver = "<xp_ffi::app::App>::deliver_child_result"
    selection = "<" + children + "definition_owned::DefinitionSession>::selection"
    att["edges"].append(dict(caller=selection, callee=leaf["log"], kind="selection callback",
                             source="children/definition_navigation.rs", mechanism="EPUB log slot"))
    # Removing seven byte setters renumbered two unrelated callbacks.
    # Resolve them by field in the installed table, including their source edges.
    prefix = "rustEpubResources(GfxRenderer&, MappedInputManager&)::{lambda(unsigned char)#"
    renamed = {prefix + str(n) + "}::_FUN(unsigned char)": leaf[field]
               for n, field in ((11, "log_enabled"), (13, "render_physical_query"))}
    for edge in att["edges"]:
        if edge["callee"] in renamed:
            edge["callee"] = renamed[edge["callee"]]
    for label, row in spec["routes"].items():
        steps = row["segments"]
        for index, name in enumerate(steps):
            if name in renamed:
                steps[index] = renamed[name]
        if label == "d1-render-body-settings":
            assert "XpEpubSettings*" in steps[-1]
            # The closure tail-calls body. The stock edge check verifies
            # the whole path, including the direct sampler and record calls.
            draw = steps[-2]
            assert draw.endswith("definition_view::Drawing>::draw")
            path = [draw + "::{closure#0}", draw.removesuffix("draw") + "body", settings, "xp_settings_record"]
            changes[label] = dict(before=steps[-1:], after=path)
            steps[-1:] = path
            continue
        if "<xp_ffi::app::App>::definition_result" in steps:
            end = steps.index("<xp_ffi::app::App>::definition_result") + 1
            if end == len(steps):
                assert label == "d1-transfer-nonselection-noop"
                # Keep the generic result branch for unrelated legacy children.
                changes[label] = dict(before=steps[-1:], after=[])
                steps.pop()
                continue
            assert steps[end] == selection + "_result"
            path = delivery[:delivery.index(deliver) + 1]
            changes[label] = dict(before=steps[:end], after=path)
            steps[:end] = path
            continue
        if any("XpDefinitionSelectionRequest" in step for step in steps):
            i = steps.index(selection) + 1
            assert steps[i + 1].startswith("DefinitionPayload::selectionChild(")
            if steps[i + 2].startswith("operator new("):
                path = ["heap_caps_malloc"]
                if "heap_caps_malloc_base" in steps:
                    path += steps[steps.index("heap_caps_malloc_base"):]
            else:
                # Failure to materialize the temporary selection window still logs here.
                assert steps[i + 2].startswith("logPrintf(")
                path = [leaf["log"]] + steps[i + 2:]
            changes[label] = dict(before=steps[i:], after=path)
            steps[i:] = path
            continue
        entering = native + "onEnter()" in steps
        if not entering and native + "loop()" not in steps:
            continue
        i = steps.index(native + ("onEnter()" if entering else "loop()"))
        assert steps[i-1].startswith("ActivityManager::begin(")
        old = steps[i+1:]
        method = "enter" if entering else "input"
        path = ["<xp_ffi::app::App>::definition_clip_" + method, clip + method]
        if old[0] == native + "sampleLayout() const":
            # Labels are measured on the render task. current.py verifies the
            # same text_width call as for the selection paint routes.
            row["task"] = "render"
            path = render[:render.index(native + "render(RenderLock&&)") + 1] + old
            i = 1
        elif old[0] == native + "extractWords()":
            path.append(extract)
            if len(old) > 1:
                if old[1].startswith("operator new[]"):
                    path += ["<alloc::vec::Vec<xp_ui::dictionary::selection::Word>>::try_reserve_exact",
                             "<alloc::raw_vec::RawVecInner>::try_reserve_exact",
                             "<alloc::raw_vec::RawVecInner>::finish_grow",
                             "<xp_ffi::InternalHeap as core::alloc::global::GlobalAlloc>::alloc",
                             "heap_caps_malloc"] + old[old.index("heap_caps_malloc_base"):]
                elif old[1].startswith("GfxRenderer::ensureSdCardFontReady("):
                    path += ["xp_sd_font_prepare_spans"] + old[3:]
                else:
                    assert old[1] == "HalMemory::getDefaultHeap()"
                    path += [leaf["child_definition_heap"]] + old[1:]
        elif old[0].startswith("PersistableStore<"):
            assert old[:2] == ["PersistableStore<CrossPointSettings>::getInstance()", "pthread_mutex_init"]
            # The store singleton is inlined in the shared record accessor.
            path += [settings, "xp_settings_record"] + old[1:]
        elif old[0].startswith("OptionPopup::handleInput("):
            path += [leaf["popup_input"]] + old
        elif any(n.startswith(native + "confirmSelection(") for n in old):
            # Export and the stable sort are inline. A failed reservation now
            # opens the same error popup without a native export diagnostic.
            path.append(clip + "apply")
            if old[-1] == "HalMemory::getDefaultHeap()":
                path += [low, old[-1]]
            elif any(n.startswith("logPrintf(") for n in old):
                path.append(error)
            elif any("buildSelectedText(" in n for n in old):
                # The BMP reader reserves 16-bit rows too. The linker keeps one name.
                reserve, = [n for t in ("u16", "i16") if (n := f"<alloc::vec::Vec<{t}>>::try_reserve_exact") in by_name]
                path.append(reserve)
            else:
                path.append(clip + "finish")
        elif any(n.startswith("logPrintf(") for n in old):
            if entering:
                path.append(extract)
            path += [leaf["log"]] + old[next(j for j, n in enumerate(old) if n.startswith("logPrintf(")):]
        elif old[-1] == native + "cancel()":
            if entering or native + "applySelection(XpUiSelectionUpdate const&)" in old:
                path.append(clip + "apply")
            path.append(clip + "finish")
        else:
            assert old[-1] in ("xp_ui_selection_buttons", "xp_ui_selection_update"), old
            path.append(state + old[-1].removeprefix("xp_ui_selection_"))
        changes[label] = dict(before=steps[i-1:], after=path)
        steps[i-1:] = path
    return changes
