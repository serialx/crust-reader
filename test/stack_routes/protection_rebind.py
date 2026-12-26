"""Bind the frozen SDK stream routes to the linked Rust reader and HAL."""
import re


def rebind_protection(spec, functions, blocks, att, proof, leaves):
    owner = "xp_ffi::app::epub::book_owner::"
    old = "<" + owner + "Protection>::stream"
    items = "<" + owner + "items::Items>::stream"
    prefix = owner + "protection::"
    output = ("<xp_ffi::app::epub::section_owner::owner::ReaderSection>::start::write",
              "xp_native_page_image_write")
    addresses = {int(f["address"], 16): n for n, f in functions.items()}
    rebound = proof["protected reads"] = {}

    def paths(start, end, path=()):
        # Follow only direct production edges inside this port. Charge the
        # deepest linked path when both stored and deflated delivery exist.
        if start in path:
            return
        path = (*path, start)
        if end(start):
            yield path
            return
        children = {edge["name"] for edge in functions[start]["calls"]}
        for address in re.findall(r"\b(?:j|jr)\s+[^\n]*?([0-9a-f]{8}) <", blocks[start]):
            if int(address, 16) in addresses:
                children.add(addresses[int(address, 16)])
        for name in sorted(children):
            if name in functions and (end(name) or prefix in name or name in (old, items + "_reserved") or
                    owner + "ProtectionLoan>" in name or owner + "ReaderBook>" in name or
                    name.startswith(("xp_content_", "OUTLINED_FUNCTION_"))):
                yield from paths(name, end, path)

    def deepest(start, end):
        choices = list(paths(start, end))
        assert choices, (start, end)
        return max(choices, key=lambda p: (sum(functions[n]["frame"] for n in p), len(p)))

    for label, route in spec["routes"].items():
        chain = route["segments"]
        if label == "session-protection-close-physical":
            first = chain.index("<xp_ffi::app::epub::EpubSession>::drop_book")
            last = chain.index("HalFile::~HalFile()")
            path = deepest(chain[first], lambda n: n == chain[last])
            assert "xp_content_release" in path
        elif old in chain:
            first = chain.index(old) - 1
            caller = chain[first]
            if caller == items and items not in functions:
                caller += "_reserved"
            last = next(i for i in range(first + 2, len(chain)) if chain[i] in output or
                        chain[i].startswith(("HalFile::read(", "logPrintf(", "freeink::content::WolfsslCrypto::aes",
                                             "<xp_core::inflate::DecoderState<")))
            target = chain[last]
            if target in output:
                # Both callers supply a synchronous sink for the full read.
                # The compiler may keep the emit closure out of line. Require
                # a linked path through feed to the actual indirect sink call.
                emit = f"<{prefix}book::Book>::read::<{prefix}platform::read::{{closure#0}}>::{{closure#0}}"
                def sink_call(name):
                    return (name == emit or f"{prefix}stream::Inflater>::feed" in name) and re.search(
                        r"\b(?:jalr|jr)\s+(?!ra\b)\w+$", blocks[name], re.M)
                choices = [p for p in paths(caller, sink_call)
                           if any(f"{prefix}stream::Inflater>::feed" in n for n in p)]
                assert choices, (caller, target)
                path = max(choices, key=lambda p: (sum(functions[n]["frame"] for n in p), len(p)))
                att["edges"].append(dict(caller=path[-1], callee=target, kind="typed callback", via=prefix + "platform::read",
                    source="book_owner/protection/platform.rs: read",
                    mechanism="The protected stream forwards each inflated chunk to the borrowed reader sink."))
                path = (*path, target)
            else:
                path = deepest(caller, lambda n: n == target)
        else:
            continue
        rebound[label] = path
        chain[first+1:last] = path[1:-1]
    assert "session-protection-close-physical" in rebound
    assert {"section-protected-" + suffix for suffix in (
        "physical-read", "diagnostic", "aes128", "aes256", "inflate", "output-write")} <= rebound.keys()

    # Removing the close leaf renumbered the following void* lambdas.
    # Read each target from the linked table by field, before popup replay.
    moved = {}
    for index, field in ((2, "file_size"), (4, "file_close"), (5, "popup_close"), (6, "popup_active")):
        leaf, = [entry for entry in leaves if entry["field"] == field]
        previous = f"rustEpubResources(GfxRenderer&, MappedInputManager&)::{{lambda(void*)#{index}}}::_FUN(void*)"
        moved[previous] = leaf["function"]
    proof["EPUB protection leaf retirement"] = moved
    for route in spec["routes"].values():
        route["segments"] = [moved.get(name, name) for name in route["segments"]]
    for edge in att["edges"]:
        for key in ("caller", "callee"):
            edge[key] = moved.get(edge[key], edge[key])

    # Some links keep File::close as a tail dispatch behind the cache destructor.
    cache = "core::ptr::drop_glue::<" + owner + "BookCache>"
    close = "<" + owner + "File>::close"
    chain = spec["routes"]["session-teardown-cache-close"]["segments"]
    if cache in chain and any(edge["name"] == close for edge in functions[cache]["calls"]):
        index = chain.index(cache) + 1
        leaf, = [entry for entry in leaves if entry["field"] == "file_close"]
        assert chain[index] == leaf["function"]
        offset = leaf["index"] * 4
        site = re.search(rf"lw\s+(\w+),{offset}\(\w+\)\n[^\n]*\b(?:jr|jalr)\s+\1\b", blocks[close])
        assert site, blocks[close]
        chain.insert(index, close)
        att["edges"].append(dict(caller=close, callee=leaf["function"], via=cache,
            kind="linked callback table and field offset", source="book_owner.rs File::close",
            mechanism=site[0]))
        proof["cache close leaf"] = dict(caller=close, site=site[0], target=leaf)
