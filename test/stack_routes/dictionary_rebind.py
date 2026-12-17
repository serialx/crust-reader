"""Bind changed dictionary call edges against this ELF, without editing the ledger."""

import json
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
        if old == "<xp_ffi::app::epub::book_owner::Protection>::stream":
            new = "xp_ffi::app::epub::book_owner::protection::stream"
        elif "StableOwner<" in old and "DefinitionSession> as core::ops::drop" in old:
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
                    if plain in by_name:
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
        "open": ("child_lookup_open", 102),
        "index": ("child_lookup_index", 103),
        "find": ("child_lookup_find", 104),
        "payloadFind": ("child_definition_payload_find", 113),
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


def rebind_plain(spec, by_name, att, instruction_edge):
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
            path.append("<xp_ffi::app::epub::abi::XpEpubLeaves>::font_release")
            end = i + 2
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
                    instruction_edge(measure, steps[i + 4])
                    path.append(measure)
                    break
            end = i + 4
        proof[label] = dict(before=steps[i - 2:end], after=path)
        steps[i - 2:end] = path
    return proof
