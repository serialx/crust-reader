"""Rebind the recorded EPUB load and CSS callbacks to the book owner methods."""


import re


def book_drops(functions, boxed, reader, cache):
    # The comparison link folds ReaderBook into Box. Only omit its frame
    # when the boxed destructor itself makes the linked call to BookCache.
    if reader in functions:
        return [boxed, reader]
    if not any(call["name"] == cache for call in functions[boxed]["calls"]):
        raise ValueError(f"No linked ReaderBook drop or direct {boxed} -> {cache} call")
    return [boxed]


def rebind(routes, functions, leaves, attestations, blocks):
    old = "xp_core::book::load"
    if old in functions:
        return
    book = "xp_ffi::app::epub::book_owner::"
    context = f"<{book}load::Context>::"
    for label, route in routes.items():
        chain = route["segments"]
        if old not in chain:
            continue
        i = chain.index(old)
        assert chain[i + 1] == book + "load::operation"
        target = chain[i + 2]
        via = [f"<{book}ReaderBook>::load_for", context + "run"]
        end = i + 2
        if target == f"<{book}package::document::Context>::run":
            via.append(context + "parse")
        elif target == f"<{book}BookCache>::load":
            via.append(context + "load_metadata")  # current.py checks load_for and the physical read.
        elif target == "xp_core::book_io::txt::build_cache":
            via.append(context + "build_text")
            if target not in functions:
                # The typed schedule is in build_text. Follow the linked control
                # closure and the logging helpers that survive at this log level.
                assert chain[end + 1:end + 3] == [book + "txt::build::build::control", book + "log::formatted"]
                control = book + "txt::build::build::{closure#0}"
                assert any(call["name"] == control for call in functions[via[-1]]["calls"])
                via.append(control)
                via.extend(name for name in (book + "log::message", book + "log::with_bytes") if name in functions)
                end += 2
        elif label == "warm-owner-close-physical":
            via.extend([context + "reset_metadata", f"core::ptr::drop_glue::<{book}BookCache>"])
        elif target == "xp_core::book::css::parse_files":
            assert chain[end + 1] == book + "css::files::call"
            via.append(context + "parse_css")
            end += 2
            if label == "css-enumeration-read":
                assert chain[end].startswith(f"<{book}zip::Archive>::enumerate::")
                end += 1  # The loop calls Archive::next directly.
            if label == "css-bounded-sort":
                chain[end:] = [s.replace("xp_core::book::css::CssEntry", "[u8; 24]") for s in chain[end:]]
        else:
            assert target == f"<{book}writer::Writer>::build", (label, target)
        chain[i:end] = via

    # The package passes can inline into run. Pin both the trait call and
    # the fallible operation it wraps. linked.routes checks every direct edge.
    document = book + "package::document::Context"
    service = f"<{document} as xp_core::book::document::Services>::call"
    for route in routes.values():
        chain = route["segments"]
        for i in reversed(range(len(chain))):
            if chain[i] != book + "package::document::call":
                continue
            assert chain[i - 2] == f"<{document}>::run"
            policy = chain[i - 1]
            assert policy in ("xp_core::book::document::opf", "xp_core::book::document::container")
            chain[i - 1:i + 1] = [name for name in (policy, service) if name in functions] + [f"<{document}>::call"]

    # The linked session drops the boxed book before reaching BookCache.
    chain = routes["session-teardown-cache-close"]["segments"]
    cache = f"core::ptr::drop_glue::<{book}BookCache>"
    boxed = f"core::ptr::drop_glue::<alloc::boxed::Box<{book}ReaderBook>>"
    if cache in chain and boxed in functions:
        i = chain.index(cache)
        if f"<{boxed}>" in blocks[chain[i - 1]]:
            reader = f"core::ptr::drop_glue::<{book}ReaderBook>"
            chain[i:i] = book_drops(functions, boxed, reader, cache)

    # Reuse the verified cache destructor suffix for the warm reset.
    warm = routes["warm-owner-close-physical"]["segments"]
    if cache in warm and cache in chain:
        i, j = warm.index(cache) + 1, chain.index(cache) + 1
        close = f"<{book}File>::close"
        if chain[j] == close and warm[i] == chain[j + 1]:
            warm.insert(i, close)

    # The retry closure calls CssCache::load. Follow the version read through
    # FileSlot, with the same physical read slot as the metadata route.
    chain = routes["section-css-cache-read"]["segments"]
    i = chain.index(book + "css::run")
    end = chain.index(book + "css::run::operation") + 1
    slot = f"<{book}writer::io::FileSlot>::"
    read = next(row for row in leaves if row["field"] == "file_read")
    assert chain[end] == read["function"]
    chain[i:end] = [f"<{book}css::CssCache>::load", slot + "read_array::<1>",
                    slot + "read_exact", slot + "read_some", slot + "read"]
    offset = 4 * read["index"]
    site = re.search(
        rf"lw\s+(\w+),{offset}\(\w+\)\n(?:[^\n]*\bmv\s+[^\n]*\n){{0,3}}[^\n]*\bjalr\s+\1\n",
        blocks[slot + "read"],
    )
    assert site, blocks[slot + "read"]
    attestations["edges"].append(dict(
        caller=slot + "read", callee=read["function"], kind="linked callback table and field offset",
        source="rust/crates/xp-ffi/src/app/epub/book_owner/writer/io.rs, FileSlot::read",
        mechanism=f"XpEpubLeaves.file_read at offset {offset}, {site[0].strip()}"))


def loans(routes, functions, edge, *, gh_release):
    """Keep the work on each side of the former synchronous row visitors."""
    ep = "xp_ffi::app::epub::"
    session = f"<{ep}EpubSession>::"
    book = ep + "book_owner::"
    query = book + "queries::toc"
    select = f"<{ep}section_owner::toc::TocQuery>::select"
    log = book + "log::"
    checked = {}
    for label, route in routes.items():
        chain = route["segments"]
        if book + "queries::spine" in chain:
            i = chain.index(book + "queries::spine")
            assert chain[i-1] == session + "book_loading_log"
            assert chain[i+1:i+3] == [session + "book_loading_log::receive", session + "book_format_log"]
            if gh_release:
                # book_render.rs:212–224 still reads the href. release_proof.logs
                # verifies the two model reads and removes only the debug suffix.
                assert session + "book_log_formatted" not in functions
                del chain[i:i+2]
                path = [chain[i-1], f"<{book}ReaderBook>::spine_href"]
            else:
                chain[i:i+2] = [session + "book_log_formatted"]
                path = chain[i-1:i+2]
        elif query in chain:
            i = chain.index(query)
            caller, target = chain[i-1], chain[i+1]
            if caller == ep + "section_owner::book::toc":
                continue  # This pin already follows BookCache directly in current.py.
            if target == session + "with_chapter_title::title":
                assert caller == session + "render_overlay"
                assert chain[i+2].startswith(ep + "book::with_text::receive::<")
                assert chain[i+3].endswith(">>::call_once") and chain[i+4] == session + "paint_overlay_model"
                chain[i:i+4] = [session + "render_overlay_to::{closure#1}"]
                path = [session + "render_overlay_to", *chain[i:i+2]]
            elif target == ep + "section_owner::toc::row":
                assert caller == select and "lambda(XpAppText)#4" in chain[i+2]
                del chain[i:i+2]  # native_path_hash remains indirect, bound in current.py.
                path = [caller, query + "_row"]
            elif target == caller + "::fill" or target == ep + "children::activity::chapter_selected":
                assert target not in functions
                del chain[i:i+2]
                path = chain[i-1:i+1]
            elif target == f"core::ptr::drop_glue::<{book}cache::Toc>":
                assert caller.endswith("::subtitle")
                del chain[i]  # The owner now drops the row. audit.py proves the merged free.
                path = [caller, query + "_row"]
            else:
                chain[i] = query + "_row"
                if target == log + "formatted":
                    if gh_release:
                        # queries.rs:169–181 logs at level 0. The level 1
                        # diagnostics survive in BookCache::toc (cache.rs:393).
                        assert not any(c["name"].startswith(log) for c in functions[chain[i]]["calls"])
                        chain.insert(i+1, f"<{book}BookCache>::toc")
                    else:
                        chain[i+1:i+1] = [log + part for part in ("message", "with_bytes") if log + part in functions]
                    path = chain[i:chain.index(target)+1]
                elif target == f"<{book}cache::Cursor>::string":
                    chain.insert(i+1, f"<{book}BookCache>::toc")
                    path = chain[i:i+3]
                else:
                    assert target.endswith("::row") or "Cursor>::text" in target
                    path = [chain[i], f"<{book}BookCache>::toc"]
        elif (select, log + "formatted") in zip(chain, chain[1:]):
            i = chain.index(select)
            chain[i+1:i+1] = [log + part for part in ("message", "with_bytes") if log + part in functions]
            path = chain[i:chain.index(log + "formatted")+1]
        else:
            continue
        checked[label] = [edge(a, b) for a, b in zip(path, path[1:])]
    return checked
