"""Continue the X3 task routes through stored renderer callbacks."""

from collections import defaultdict
from functools import cache
import json
from pathlib import Path
import re
from inline_sites import Reader
import sys

from graph_inventory import graph, reachable
from linked import ConfigError, _tool, _elf_words, aliases, digest, require
import platform_names
import dialog_routes
import display_routes
import kept_routes
import list_frame
import replay_dictionary as dictionary
import page_scan
import resident_decode
import replay_owners as owners
import replay_reader as reader
from screen_stack import Image
import splash_text
import image_files
import popup_layer as popups
import text_logs
import toolbar_replay as toolbar
import viewer_page
import viewer_replay as viewer
import xtc_chapters as xtc
import xtc_page

ROOT = Path(__file__).resolve().parents[2]
POLICY = ROOT / "scripts/rust_ports/policy.txt"
POLYGON_SOURCES = ("freeink-sdk/libs/ui/FreeInkUI/include/FreeInkUIGfxRenderer.h", "src/activities/RustAppResources.cpp",
                   "lib/GfxRenderer/GfxRenderer.cpp")
REPLAY = "PresentationSource.replay"
USE = "PresentationSource.use"
PAINT = "PresentationRows.paint"
FEED = "DisplaySource.paint"
PLANE = "DisplayPlaneSource.paint_plane"
FROZEN = ("band", "release", "redrawScratch", "planBytes")
OPTIONAL = ("prepare", "releasePixels")
LIST_DELIVERY = {viewer.UNDERLAY, viewer_page.GROUP}
LIMITS = {"loop": 8192, "render": 6656}
# Only a kept list lends rows with this copy, so no general site reaches it. kept_routes.py follows it.
KEPT = {"KeptList." + PAINT: kept_routes.LIST[1]}
# app/scene/shown.rs sends a shown screen again, with the border of a screenshot or without it.
SHOWN = "<xp_ffi::app::scene::shown::Frame>::"
SHOWN_FEED = "xp_screen_feed"
REDRAW_ROWS = "Screen." + USE
VISITS = {popups.ABOVE: "Popup." + USE, popups.REDRAW: REDRAW_ROWS}


def bindings(lines, frames):
    slots = defaultdict(dict)
    for line in lines:
        fields = line.partition("#")[0].split()
        if fields[:1] != ["rustslot"]:
            continue
        require(len(fields) == 3, f"Malformed rustslot {fields}")
        _, slot, name = fields
        owner, _, kind = slot.partition(".")
        require(owner, f"Missing replay owner {slot}")
        if slot in KEPT:
            require(name == KEPT[slot] and name in frames, f"Changed kept screen slot {slot}: {name}")
            continue
        table, _, operation = kind.partition(".")
        if table in ("Basic", "Prepared", "DetachedRows"):
            allowed = (*FROZEN, *OPTIONAL) if table == "DetachedRows" else FROZEN
            require(operation in allowed, f"Unknown replay slot {slot}")
            kind = operation
        else:
            require(kind in (REPLAY, USE, PAINT, FEED, PLANE, reader.PAGE, reader.POPUP, toolbar.RELEASED,
                             kept_routes.PORT, kept_routes.RELEASE), f"Unknown replay slot {slot}")
        require(name in frames, f"Unlinked rustslot {slot}: {name}")
        require(slot not in slots[kind], f"Duplicate rustslot {slot}")
        slots[kind][slot] = name
    require(slots, "No rustslots in policy")
    return dict(slots)


def targets(slots, kind):
    names = sorted(set(slots.get(kind, {}).values()))
    require(names, f"No targets for stored call {kind}")
    return names


def indirect_sites(blocks, locations):
    # Include register tails. A resolved AUIPC pair has an address annotation.
    pcs = {m[1]: n for n, body in blocks.items()
           for m in re.finditer(r"^([0-9a-f]+):\s+\w+\s+(?:jalr|jr)\s+\w+$", body, re.M)}
    traces = defaultdict(list)
    for pc, chain in locations.lookup(pcs).items():
        names, lines = zip(*chain)
        traces[pcs[pc]].append((pc, list(names), list(lines)))
    return traces


def classify(function):
    if function.startswith("PresentationSource::captureDetachedRows("):
        return REPLAY, "capture"
    if function.startswith("PresentationSource::withPresentationRows("):
        return REPLAY, "visit"
    if hit := popups.classify(function):
        return hit
    if function == SHOWN + "paint":
        return PAINT, "paint"
    if function == "xp_option_paint":
        return "band", "option"
    if function.startswith(toolbar.FINISH):
        return toolbar.RELEASED, "baseline"
    if function.startswith("PresentationRows::paintRows("):
        return PAINT, "paint"
    if function.startswith("DetachedRows::"):
        method = function.split("::")[1].split("(")[0]
        if method in (*FROZEN, *OPTIONAL, "reset"):
            return ("release" if method == "reset" else method), "detached"
    if function in (reader.ROOT, reader.ACTION + "replay", reader.ACTION + "detach"):
        return reader.PAGE, "page"
    if function.startswith("<xp_ffi::app::sleep_device::rows::Detached as "):
        if ">::prepare_existing::" in function:
            return "prepare", "sleep"
        if function.endswith(">::release_pixels"):
            return "releasePixels", "sleep"
    if function.endswith("DisplaySource as xp_display::frame::Source>::paint"):
        return FEED, "upload"
    if function.startswith("<xp_ffi::app::sleep_device::rows::Pixels as ") and function.endswith(">::drop"):
        return "release", "sleep"
    if function.startswith("<xp_ffi::app::sleep_device::rows::Detached as ") and function.endswith(">::band"):
        return "band", "sleep"
    if function.startswith("xp_ffi::app::sleep_device::rows::scratch::"):
        return "redrawScratch", "sleep"
    return None


def inventory(slots, traces, native=False):
    sites = defaultdict(list)
    for caller, calls in traces.items():
        for pc, functions, locations in calls:
            hit = classify(functions[0])
            if hit:
                kind, mode = hit
                if native and kind not in (REPLAY, PAINT, FEED):
                    continue
                if kind in OPTIONAL + (reader.PAGE, toolbar.RELEASED) and kind not in slots:
                    continue  # Older policies have only native recipes, pages and toolbars.
                if kind == toolbar.RELEASED and not any("FreeInkDisplay.cpp:663" in l for l in locations):
                    continue  # The other calls of the same function go to the panel driver.
                names = [] if mode == "option" or (native and kind != REPLAY) else targets(slots, kind)
                sites[caller].append(dict(pc=pc, kind=kind, mode=mode, source=locations, targets=names))
    seen = {row["kind"] for group in sites.values() for row in group}
    # Visitors call the popup slot. replay_reader.py binds each of them.
    require(set(slots) - {PLANE, USE, reader.POPUP} <= seen, f"Missing linked dispatch: {set(slots) - seen}")
    return dict(sites)


def task_chain(row):
    # The physical sleep inventory starts at Arduino's loopTask. Use the
    # same FreeRTOS wrapper as the selected loop routes for new branches.
    chain = tuple(row["chain"])
    if chain[0] == "loopTask(void*)":
        return ("vPortTaskWrapper", *chain)
    return chain


def prefixes(routes, graph, entries, immediate=()):
    """Keep every distinct selected prefix. Follow unselected direct callers back to it."""
    parents = defaultdict(set)
    for caller, children in graph.items():
        for child in children:
            parents[child].add(caller)
    ancestors = reachable(parents, entries)
    known = defaultdict(set)
    for row in routes.values():
        chain = task_chain(row)
        for i, name in enumerate(chain):
            if name in ancestors:
                task = "render" if "ActivityManager::renderTaskLoop()" in chain else row["task"]
                known[name].add((task, tuple(chain[:i+1])))

    for chain in immediate:
        known[chain[-1]].add(("loop", chain))

    def walk(path):
        n = path[0]
        for task, chain in known[n]:
            # Only SLEEP_REQUESTED freezes the old screen and enters
            # Sleep, even on the immediate path (app/mod.rs:1887-1900).
            if "xp_app_event" not in chain and (
                ("xp_native_sleep_capture" in path and ">>::drain::" in n)
                or "<xp_ffi::app::sleep_device::Screen>::enter" in path
            ):
                continue
            if n.startswith("enterDeepSleep(") and path[1:2] == ("SleepNetwork::join(bool)",):
                continue  # Join keeps driver::sleep_events live. BeforeSync uses joinForSleepSync.
            yield task, chain + path[1:]
        # Keep tracing other callers even if one prefix is already in the
        # selected inventory. Stop at the task roots and event gates. Their
        # selected prefixes already distinguish the sleep and input events.
        # Following arbitrary owners through shared drop glue would splice
        # e.g. a catalog HTTP request onto a sleep-only destructor.
        if known[n] and (n in ("xp_app_event", "xp_app_loop", "xp_app_render", "loopTask(void*)")
                         or ">>::drain::" in n or " as xp_ui::app::Services<" in n
                         or n.startswith("core::ptr::drop_glue::")):
            return
        for parent in sorted(parents[n]):
            if parent in path:
                continue
            if ("transfer::Run as xp_ui::network::web::Effects>::call" in n
                    and "xp_ffi::plugin::drain::after_join" in path and "web::State>::start::" not in parent):
                continue  # web.rs:249 is the sole PluginDrain operation.
            if n.startswith("enterDeepSleep(") and path[1:2] != ("SleepNetwork::join(bool)",):
                continue
            # Only event 2 reaches apply() and sends ConnectedDetails.
            # See network/wifi.rs:595-646,733 and wifi_owner/mod.rs:422,466.
            if "xp_ffi::plugin::drain::after_join" in path:
                if "wifi::EffectHost>::call" in n and "wifi::State>::apply::" not in parent:
                    continue
                if "wifi_owner::Wifi<" in n and n.endswith(">::run") and parent.endswith(("::enter", "::keyboard_returned")):
                    continue
            yield from walk((parent, *path))

    result = {}
    for entry in sorted(entries):
        paths = set(walk((entry,)))
        require(paths, f"No task prefix for {entry}")
        result[entry] = sorted(paths)
    return result


def costs(frames, restored):
    def size(path):
        # Keep every caller unless the screen audit proved SP restored at every jump.
        active = peak = 0
        for a, b in zip(path, path[1:]):
            peak = max(peak, active + frames[a])
            if (a, b) not in restored:
                active += frames[a]
        return max(peak, active + frames[path[-1]])
    return size


def continuations(root, outgoing, terminal, size, symbols, upload=None, edge_tails=None, nested=None):
    """Keep both the peak and the deepest path through each nested slot."""
    active = []

    @cache
    def visit(n, uploaded=False):
        require(n not in active, f"Recursive replay continuation at {n} via {active}")
        active.append(n)
        tail = terminal(n)
        choices = {None: tail or ((n,), 0)}
        if not tail:
            for child in sorted(outgoing(n)):
                # prepare() rasterizes the first band before install. That
                # read clears popupsDeferred (ListBandPresentation.cpp: deliver, prepare).
                # app/scene/shown.rs prepares its frame in the same way, and layers.rs: read
                # clears the mark of the Rust frame before it restores the popups.
                if uploaded and child in ("ListBandPresentation::restorePopups()", viewer_page.VISIT + "restore", list_frame.RESTORE):
                    continue
                # Only the exact recorder edge can use a command-specific bound.
                if edge_tails and (n, child) in edge_tails:
                    tails = {None: edge_tails[n, child]}
                elif nested and child in nested:
                    tails = nested[child]
                else:
                    tails = visit(child, uploaded or n == upload)
                for key, (chain, extra) in tails.items():
                    candidate = (n, *chain)
                    if key not in choices or size(candidate) + extra > size(choices[key][0]) + choices[key][1]:
                        choices[key] = candidate, extra
        if n in symbols:
            choices[n] = choices[None]
        active.pop()
        return choices
    return visit(root)


def polygon_sort(blocks, direct, sources):
    """std::sort recurses only above 16 values. A polygon row has at most one crossing per corner."""
    fill = "GfxRenderer::fillPolygon("
    loops = [n for n in blocks if n.startswith("void std::__introsort_loop<int*, int, __gnu_cxx::__ops::_Iter_less_iter>(")]
    if not loops:
        return
    loop, = loops
    callers = {n for n, targets in direct.items() if loop in targets and n != loop}
    require(callers and all(n.startswith(fill) for n in callers), f"Review integer sort: {sorted(callers)}")
    callers_of_fill = {n for n, targets in direct.items() if callers & set(targets) and n not in callers}
    require(all(n.startswith(("freeink::ui::GfxRendererTarget::triangle(", "xp_home_ribbon"))
                for n in callers_of_fill), f"Review polygon callers: {sorted(callers_of_fill)}")
    triangle, resources, renderer = sources
    require("renderer.fillPolygon(xs, ys, 3, " in triangle, "Changed triangle corners")
    require(resources.count("fillPolygon(") == 1
            and "renderer.fillPolygon(xs, ys, 5, ink);" in resources, "Changed polygon corners")
    require("for (int i = 0; i < numPoints; i++) {\n      if ((yPoints[i] < scanY" in renderer
            and renderer.count("nodeX[nodes++]") == 1
            and "std::sort(nodeX.get(), nodeX.get() + nodes);" in renderer, "Changed polygon rows")
    # 64 bytes are 16 int values. The first test leaves before either deep branch.
    guard = re.search(r"\sli\s+(\w+),64\n[^\n]*\ssub\s+(\w+),\w+,\w+\n[^\n]*\sbge\s+(\w+),(\w+),", blocks[loop])
    require(guard and guard[1] == guard[3] and guard[2] == guard[4]
            and not re.search(r"\sjalr?\s", blocks[loop][:guard.end()]), "Changed integer sort guard")
    direct[loop] = set()


def measure(paths, sites, slots, visitors, overlay, behind, size, exclude=None, shows=frozenset()):
    """Expand all prefixes and retain evidence for each distinct continuation."""
    excluded = []
    tails = {}
    results = []
    maxima = {}
    for n in sorted(paths):
        for site in sites.get(n, ()):
            kind = site["kind"]
            for task, path in sorted(set(paths[n])):
                visitor = visitors[n] if site["mode"] == "visit" else None
                branches = [(path, visitor)]
                if kind == REPLAY and n in overlay:
                    branches.append((path + overlay[n], None))
                for chain, use in branches:
                    alternatives = {}
                    skipped = {}
                    # A one-time capture makes no copy for sleep.
                    late = popups.captured_by(chain) == popups.SHOW or chain[-1] == popups.CAPTURE and site["mode"] == "visit"
                    for slot, root in slots[kind].items():
                        if exclude and (kind == REPLAY or slot.partition(".")[0]
                                        in reader.GROUPS + dictionary.GROUPS + toolbar.GROUPS
                                        or root == "xp_keyboard_replay"):
                            reason = exclude(chain, site["mode"], root)
                            if reason:
                                skipped[root] = reason
                                continue
                        if kind == FEED:
                            if list_frame.foreign_feed(slot, chain, shows):
                                continue
                            if "xp_ffi::app::scene::list::present" in chain and slot.startswith("Sleep"):
                                continue
                            if any("sleep_device" in v for v in chain) and slot.startswith("List."):
                                continue
                            # Only a label update installs this feed. Its frame
                            # removes it on drop (epub/render/actions.rs:424-458).
                            if slot.startswith("ReaderAction.") and "xp_reader_action_popup" not in chain:
                                continue
                            # Only a new toolbar installs this feed. The panel keeps it until the
                            # baseline is written (epub/toolbar_bands/pending.rs: Direct).
                            if slot.startswith(toolbar.DIRECT + ".") and not any(
                                    v == toolbar.SESSION + "prepare_toolbar" or v.startswith(toolbar.FINISH) for v in chain):
                                continue
                            # Only a drawn page installs this one and removes it (epub/xtc/rows.rs: upload).
                            if slot.startswith(xtc_page.GROUP + ".") and xtc_page.UPLOAD not in chain:
                                continue
                            # Only publication.rs present() installs the feed of a
                            # page with a dialog. It removes it before it returns.
                            if slot.startswith("Dictionary.") != (dictionary.PRESENT in chain):
                                continue
                        args = (slot, use, "xp_native_sleep_capture" in chain)
                        variants = [args + (False, None, True) if late else args]
                        if exclude and owners.pixels_ready(root):
                            variants = [args + (True,)]
                        elif root == viewer_page.ROOT:
                            variants = [args + (False, arm) for arm in (viewer_page.arms(chain) if exclude else viewer_page.ARMS)]
                        elif exclude and (rows := owners.reader_rows(chain, root)):
                            # One record holds one kind. Follow each kind alone.
                            variants = [args + (False, row, late) for row in rows]
                        for target, (tail, extra) in (item for v in variants for item in behind(*v).items()):
                            if target is None:
                                continue
                            total = size(chain + tail) + extra
                            if target not in alternatives or total > alternatives[target]["total"]:
                                index = tails.setdefault((tail, extra), len(tails))
                                alternatives[target] = dict(total=total, tail=index)
                    if skipped:
                        excluded.append(dict(task=task, prefix=chain, pc=site["pc"], reasons=skipped))
                        if len(skipped) == len(slots[kind]):
                            continue
                    require(alternatives, f"No replay continuation for {n}")
                    for target, variant in alternatives.items():
                        key = task + "/" + target
                        if key not in maxima or variant["total"] > maxima[key]["total"]:
                            maxima[key] = dict(**variant, task=task, prefix=chain, pc=site["pc"])
                    results.append(dict(task=task, prefix=chain, pc=site["pc"], dispatch_depth=len(path),
                                        targets=alternatives, total=max(v["total"] for v in alternatives.values())))
    return dict(routes=results, maxima=maxima, excluded=excluded, tails=[dict(chain=c, extra=e) for c, e in tails])


def matched_totals(rows, results):
    """Preserve the historical measurement and expose the inclusive route total."""
    dispatch = {}
    endings = {}
    endpoints = {task_chain(row) for row in rows.values()}
    for i, r in enumerate(results):
        path = tuple(r["prefix"])
        # Some historical chains end one hop before the pointer, e.g.
        # sleep recheck. Also fold the owned-popup alternative into the
        # original dispatch instead of losing its nested capture.
        def keep(table, anchor):
            if anchor not in table or r["total"] > results[table[anchor][0]]["total"]:
                table[anchor] = [i]
            elif r["total"] == results[table[anchor][0]]["total"]:
                table[anchor].append(i)
        keep(dispatch, path[:r["dispatch_depth"]])
        for j in range(1, len(path)+1):
            if path[:j] in endpoints:
                keep(endings, path[:j])
    matched = {}
    for label, row in rows.items():
        chain = task_chain(row)
        variants = [dispatch[chain[:i]] for i in range(1, len(chain)+1) if chain[:i] in dispatch]
        if chain in endings:
            variants.append(endings[chain])
        if variants:
            # The same row can match both a dispatch prefix and an ending.
            # Keep the original first winner for the numeric and alias checks.
            peak = max(results[group[0]]["total"] for group in variants)
            winners = list(dict.fromkeys(i for group in variants if results[group[0]]["total"] == peak
                                         for i in group))
            matched[label] = dict(before=row["total"], replay=winners[0], total=max(row["total"], peak))
            if len(winners) > 1:
                matched[label]["ties"] = winners
    return matched


def task_callers(direct, traces, one, bind):
    # Source and task dispatch, including inlined calls not present in the old route list.
    callers = {n: set(children) for n, children in direct.items()}

    def connect(a, b, source):
        callers[a].add(bind(a, b, source))

    app = "xp_ffi::app::"
    anon = "(anonymous namespace)::"
    service = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::"
    drain = one("<xp_ui::app::Application<xp_ffi::app::Owner>>::drain::", "App>")
    connect(app + "driver::prepare", one(anon + "serviceConsole("), "driver.rs:273")
    connect(app + "take_screenshot", one(anon + "appRuntime()::{lambda(char const*, bool,", "*))"), "screenshot.rs:78")
    # The join now reaches the Rust label through direct calls.
    connect(app + "driver::sleep_events", one("enterDeepSleep("), "driver.rs:91")
    for n in direct:
        if " as xp_ffi::app::Session>::" in n:
            method = n.split("::")[-1]
            caller = {"enter": service + "enter", "exit": service + "exit", "render": "xp_app_render",
                      "input": "<xp_ffi::app::App>::activity_loop", "returned": service + "deliver_result",
                      "failed_push": drain}.get(method)
            if caller:
                connect(caller, n, "/app/mod.rs:")
        if any("section_owner/services.rs:43" in l for _, _, loc in traces[n] for l in loc):
            for name in ("build_popup", "indexing_popup"):
                connect(n, app + "epub::book_render::" + name, "section_owner/services.rs:43")
    return callers


def shared_terminals(data, physical, frames, size, direct, walk=None):
    """Reuse the screen audit's checked render, font and SD continuations.

    A walk replaces each recorded text ending by the deepest linked one."""
    shared = defaultdict(list)
    for row in data["routes"].values():
        chain = row["chain"]
        for i, n in enumerate(chain):
            if n.startswith(("ListBandPresentation::screenHeader(", "ListBandPresentation::text(",
                             "ListBandPresentation::footer(", popups.DIALOG_PAINT, "xp_ffi::app::text_paint::draw",
                             "GfxRenderer::", "xp_native_sd_", "xp_font_", "xp_ffi::font", "heap_caps_",
                             "<xp_ffi::app::abi::Resources>::text_width",
                             "<xp_layout::para::paragraph::Metrics>::", "xp_ffi::page_render::direct::record",
                             "xp_ui_plan_text", "<xp_ffi::app::text_fit::Fit>::",
                             "<xp_ffi::text_run::Run>::", "<xp_core::textm::native::Engine>::")):
                shared[n].append((tuple(chain[i:]), row.get("terminal_extra", 0)))

    @cache
    def terminal(n):
        if walk and n == text_logs.GRAY:
            # The endings below do not know that this page record is frozen.
            return walk.tail(n)
        if n in shared:
            endings = [walk.deepen(*pair) for pair in set(shared[n])] if walk else shared[n]
            return max(endings, key=lambda pair: size(pair[0]) + pair[1])
        if walk and n == text_logs.SHAPER:
            # No recorded route names the Rust shaper.
            return ((n,), 0) if walk.resident else walk.tail(n)
        if n == "HalFile::~HalFile()":
            return (n,), physical["roots"]["HalFile::close()"]["returning"]["bytes"]
        if n.startswith("logPrintf("):
            return (n,), data["task_logger_bytes"] - frames[n]
        if n == reader.IDENTITY:
            return (n,), reader.identity_tail(direct, physical, frames)
        if n in physical["roots"]:
            return (n,), physical["roots"][n]["returning"]["bytes"] - frames[n]
        if n.startswith(("core::slice::sort::", "core::panicking", "core::slice::index::", "core::option::unwrap_failed",
                         "__", "std::__throw", "std::terminate", "abort", "heap_caps_", "xp_hal_",
                         "freeink_x3_", "HalDisplay::", "freeink::FreeInkDisplay::", "GfxRenderer::display")):
            return (n,), 0
    return terminal


def longest_direct(direct, size):
    reverse = defaultdict(set)
    for n, children in direct.items():
        for child in children:
            reverse[child].add(n)

    def to(a, b, *via):
        # A second, shorter route must not mask a lost linked branch.
        frontier = {a}
        for prefix in via:
            frontier = {child for n in frontier for child in direct.get(n, ()) if child.startswith(prefix)}
            require(frontier, f"Missing direct hop {prefix} on {a} -> {b}")
        if via:
            require(any(b in direct[n] for n in frontier), f"Missing final hop on {a} -> {b}")

        def walk(n, path):
            if n == b:
                yield path
                return
            for child in sorted(direct.get(n, set()) - set(path)):
                if child in ancestors:
                    yield from walk(child, (*path, child))
        ancestors = reachable(reverse, [b])
        best = max(walk(a, (a,)), key=size, default=None)
        require(best, f"Missing direct path {a} -> {b}")
        return best
    return to


def home_thumbnail(functions, work):
    # abi.rs:619 and RustAppResources.cpp:227. Verify the thumbnail service
    # at word six of the X3 table. Icons use direct plan calls.
    root = "rustAppResources(GfxRenderer&, MappedInputManager&)::"
    addresses = [int(line.split()[0], 16) for line in (work / "symbols.txt").read_text().splitlines()
                 if line.endswith(" " + root + "resources")]
    require(len(addresses) == 1, "Missing Home resources table")
    words = _elf_words((work / "firmware.elf").read_bytes(), addresses[0], 7)
    require(words, "Unreadable Home resources table")
    signature = "XpAppText, long, unsigned char (*)(void*, XpAppText), void*"
    target = root + f"{{lambda({signature})#1}}::_FUN({signature})"
    require(target in functions and int(functions[target]["address"], 16) == words[6],
            "Changed Home service thumbnail_path")
    return target


def joined_bindings(functions, blocks, elf):
    """Require the actual receipt writers."""
    writers = {
        "xp_transfer_replay": "xp_ffi::app::transfer::paint::bands::show",
        "xp_home_replay": "<xp_ffi::app::home::Home>::paint_frame",
        "xp_update_replay": "<xp_ffi::app::updates::Screen>::draw",
        owners.CHAPTERS: xtc.OWNER + "present",
        "xp_details_replay": "<xp_ffi::app::catalog::details::page::Page as xp_ffi::app::catalog::details::View>::render",
    }
    writers[owners.READER_LIST] = owners.READER_RECORD
    writers.update({name: caller for caller, name in owners.KO_OPTIONS.items()})
    writers[owners.KO["ManualSync"]] = "<xp_ffi::app::epub::manual_sync::ManualSync>::draw"
    for group, ty in owners.SHELLS.items():
        writers[owners.KO[group]] = f"<xp_ffi::app::catalog::shell::Shell<{ty}> as xp_ffi::app::Session>::render"
    evidence = {}
    for symbol, writer in writers.items():
        address = int(functions[symbol]["address"], 16)
        # The load of an address on a 4 KB boundary has no addi.
        page = re.compile(rf"\blui\s+\w+,0x{address >> 12:x}$" if address % 4096 == 0 else "(?!)")
        ref = f'# {functions[symbol]["address"]} <{symbol}>'
        refs = [line for n, body in blocks.items() if n.startswith(writer)
                for line in body.splitlines() if ref in line and "addi" in line or page.search(line)]
        require(refs, f"Missing linked receipt {writer} -> {symbol}")
        evidence[symbol] = refs
    evidence["ReaderList.writers"] = owners.reader_writers(functions, blocks)
    return evidence


def native_bindings(functions, blocks):
    """Release 3 stores a two-word source (PresentationSource.h:116-120).
    Check each receipt initializer against the function address in the disassembly.
    """
    anon = "(anonymous namespace)::"
    names = {
        "Crash": anon + "CrashRecord::replay",
        "Message": anon + "MessagePresentation::replay",
        "Qr": anon + "QrPresentation::replay",
        "Splash": "BootSplashPresentation::replay",
    }
    slots = {}
    evidence = {}
    for group, name in names.items():
        symbol = name + "(void*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
        require(symbol in functions, f"Missing native replay {symbol}")
        ref = f'# {functions[symbol]["address"]} <{symbol}>'
        refs = [(n, line) for n, body in blocks.items() if ref in body
                for line in body.splitlines() if ref in line and "addi" in line]
        initializer = {"Crash": anon + "prepareStartupBands(", "Splash": anon + "prepareStartupBands("}.get(group, "xp_native_simple_band_prepare")
        refs = [(n, line) for n, line in refs if n.startswith(initializer)]
        require(refs, f"No linked receipt for {group}")
        evidence[group] = refs
        slots[group + "." + REPLAY] = symbol
    return {REPLAY: slots}, evidence


SHOWN_DROP = "<xp_ffi::app::scene::shown::Frame as core::ops::drop::Drop>::drop"
DISPLAY_SOURCE = "(anonymous namespace)::physicalDisplaySource(XpDisplaySource*)"
LIST_DETACH = list_frame.UPDATE + "detach"
EPUB_DETACH = ("<xp_ffi::app::epub::abi::XpEpubLeaves as "
               "xp_ffi::app::epub::render_resources::PhysicalResources>::detach_source")
DETACH_CALLERS = {
    SHOWN_DROP: ("scene/shown.rs", 171, DISPLAY_SOURCE),
    LIST_DETACH: ("scene/list/layered.rs", 376, DISPLAY_SOURCE),
    EPUB_DETACH: ("epub/render_physical.rs", 25, DISPLAY_SOURCE),
}
# The list inlines Physical::source, so its load and jump have different lines.
DIRECT_DETACHES = {
    LIST_DETACH: (("scene/list/layered.rs", 376), ("epub/render_physical.rs", 48)),
    EPUB_DETACH: (("epub/render_physical.rs", 26), ("epub/render_physical.rs", 26)),
}


def detach_lines(decoded, pcs):
    """Use the caller's line table. addr2line can report only the codegen unit at a function boundary."""
    found = defaultdict(set)
    previous = None
    path = ""
    for line in decoded.splitlines():
        if line.endswith(":"):
            path = line[:-1]
            continue
        fields = line.split()
        if len(fields) < 3 or not fields[2].startswith("0x"):
            continue
        pc = int(fields[2], 16)
        if previous:
            start, file, number = previous
            for wanted in pcs:
                if start <= wanted < pc:
                    found[wanted].add((file, number))
        previous = None if fields[1] == "-" else (pc, path, int(fields[1]))
    return found


INLINE_DETACH = re.compile(r"^(\w+):\s+\w+\s+lw\s+(\w+),252\(a0\)\n"
                           r"(\w+):\s+\w+\s+li\s+a0,0\n(\w+):\s+\w+\s+jr\s+\2$", re.M)


def direct_detaches(blocks, leaves, decoded):
    """Prove each inline display_source tail."""
    leaf = [(r["index"], r.get("function")) for r in leaves if r["field"] == "display_source"]
    tails = {}
    for caller in DIRECT_DETACHES:
        require(leaf == [(63, DISPLAY_SOURCE)], f"Changed display_source for {caller}: {leaf}")
        body = blocks.get(caller, "")
        # One dispatch only. A second jump must not inherit this target.
        jumps = re.findall(r"^\w+:\s+\w+\s+(?:j|jr|jal|jalr)\s+", body, re.M)
        tail = INLINE_DETACH.search(body)
        require(tail and tail[2] not in ("a0", "zero", "ra") and len(jumps) == 1,
                f"Review display_source dispatch in {caller}")
        tails[caller] = (tail[1], tail[4])

    lines = detach_lines(decoded, {int(pc, 16) for pair in tails.values() for pc in pair})
    entries = []
    for caller, pcs in tails.items():
        for pc, (file, line) in zip(pcs, DIRECT_DETACHES[caller], strict=True):
            actual = lines[int(pc, 16)]
            require(actual == {("crates/xp-ffi/src/app/" + file, line)},
                    f"Changed display_source location in {caller} at {pc}: {actual}")
        file, line = DIRECT_DETACHES[caller][0]
        entries.append(dict(caller=caller, pcs=[pcs[1]], source=f"{file}:{line}", target=DISPLAY_SOURCE))
    return entries


def detach_edges(blocks, addresses):
    # Include numeric branches to the middle of a tail.
    edge = re.compile(r"^(\w+):\s+\w+\s+(.+?)[,\s]+(" + "|".join(addresses) + r")(?: <.*>)?$", re.M)
    for name, body in blocks.items():
        if any(dest in body for dest in addresses):
            for jump in edge.finditer(body):
                yield name, *jump.groups()


def inline_drop(freed, blocks, leaves, decoded):
    body = blocks.get(freed, "")
    guard = re.search(r"^(\w+):\s+\w+\s+beqz\s+a0,(\w+)(?: <.*>)?\n"
                      r"(\w+):\s+\w+\s+lw\s+(\w+),252\(a0\)\n"
                      r"(\w+):\s+\w+\s+li\s+a0,0\n(\w+):\s+\w+\s+jalr\s+\4\n\2:", body, re.M)
    require(guard and guard[4] not in ("a0", "zero", "ra")
            and len(re.findall(r"^\w+:\s+\w+\s+(?:jr|jalr)\s+", body, re.M)) == 1,
            f"Review display_source dispatch in {freed}")
    before, _, load, _, argument, dispatch = guard.groups()
    lines = detach_lines(decoded, {int(pc, 16) for pc in (before, load, dispatch)})
    for pc, file, line in ((before, "scene/shown.rs", 170), (load, "scene/shown.rs", 171),
                           (dispatch, "epub/render_physical.rs", 48)):
        actual = lines[int(pc, 16)]
        require(actual == {("crates/xp-ffi/src/app/" + file, line)},
                f"Changed display_source location in {freed} at {pc}: {actual}")

    entries = direct_detaches(blocks, leaves, decoded)
    # No jump may bypass the guard or enter an inline or leftover shared tail.
    addresses = {load, argument, dispatch}
    for block in blocks.values():
        if "252(a0)" in block:
            for tail in INLINE_DETACH.finditer(block):
                addresses.update(tail.group(1, 3, 4))
    for name, pc, _, _ in detach_edges(blocks, addresses):
        raise ConfigError(f"Unexpected display_source entry from {name} at {pc}")
    # As on default, bind must also find the source in the indirect call's inline trace.
    return [dict(caller=freed, target=DISPLAY_SOURCE, source="epub/render_physical.rs:", pcs=None), *entries]


def detach_tail(freed, direct, blocks, leaves, decoded):
    """Prove either the inline release dispatches or all three entries to one shared tail."""
    shown = (ROOT / "rust/crates/xp-ffi/src/app/scene/shown.rs").read_text().splitlines()
    require(shown[169].strip() == "if let Some(app) = crate::app::app() {"
            and shown[170].strip() == "app.epub.source(ptr::null_mut());",
            f"Changed source of {SHOWN_DROP}")
    if SHOWN_DROP not in direct[freed] and SHOWN_DROP not in blocks:
        return inline_drop(freed, blocks, leaves, decoded)
    require(SHOWN_DROP in direct[freed], f"Missing {SHOWN_DROP} in {freed}")
    for name in (freed, *DETACH_CALLERS):
        require(not re.search(r"^\w+:\s+\w+\s+(?:jr|jalr)\s+", blocks.get(name, ""), re.M),
                f"Unexpected display_source dispatch in {name}")
    leaf = [(r["index"], r.get("function")) for r in leaves if r["field"] == "display_source"]
    tail = (r"(\w+) <[^\n]+>:\n\1:\s+\w+\s+lw\s+(\w+),252\(a0\)\n"
            r"(\w+):\s+\w+\s+li\s+a0,0\n(\w+):\s+\w+\s+jr\s+\2")
    matches = [(n, m) for n in direct.get(SHOWN_DROP, ())
               if (m := re.fullmatch(tail, blocks.get(n, "").strip()))]
    require(len(matches) == 1, f"Review display_source tail of {SHOWN_DROP}")
    helper, match = matches[0]
    address, _, argument, dispatch = match.groups()
    entries = {}
    for name, pc, op, dest in detach_edges(blocks, (address, argument, dispatch)):
        require(name in DETACH_CALLERS and name not in entries and op == "j" and dest == address,
                f"Unexpected display_source entry from {name} at {pc}")
        entries[name] = pc
    for name, targets in direct.items():
        require(helper not in targets or name in entries, f"Unresolved display_source entry from {name}")
    for name in DETACH_CALLERS:
        require(name in entries, f"Missing display_source entry from {name}")

    # The shown jump has line 0. It follows the app() guard on 170 and implements the call on 171.
    guard = re.search(r"^(\w+):\s+\w+\s+beqz\s+a0,[^\n]+\n" + entries[SHOWN_DROP] + ":",
                      blocks[SHOWN_DROP], re.M)
    require(guard, f"Missing guard in {SHOWN_DROP}")
    before = int(guard[1], 16)
    lines = detach_lines(decoded, {before, *(int(pc, 16) for pc in entries.values())})
    evidence = []
    for name, (file, line, target) in DETACH_CALLERS.items():
        require(leaf == [(63, target)], f"Changed display_source for {name}: {leaf}")
        pc = entries[name]
        path = "crates/xp-ffi/src/app/" + file
        actual = lines[int(pc, 16)]
        if name == SHOWN_DROP:
            require(lines[before] == {(path, 170)} and actual in ({(path, 0)}, {(path, line)}),
                    f"Changed display_source location in {name}: {actual}")
        else:
            require(actual == {(path, line)}, f"Changed display_source location in {name}: {actual}")
        evidence.append(dict(caller=helper, pcs=[dispatch], source=f"{name} at {pc} {file}:{line}", target=target))
    return evidence


def function_references(functions, blocks, symbols):
    """Restore the missing objdump annotation for a page-aligned function pointer.

    A zero low immediate disassembles as mv. Require a straight-line pair,
    the same register throughout, and agreement between nm and the linked graph.
    Keep the original disassembly for instruction and call-site checks.
    """
    targets = {}
    for line in symbols:
        match = re.fullmatch(r"([0-9a-f]+000) [0-9a-f]+ [tTwW] (.+)", line)
        if match and functions.get(match[2], {}).get("address") == match[1]:
            targets[int(match[1], 16)] = f" # {match[1]} <{match[2]}>"
    upper = re.compile(r"^([0-9a-f]+):[ \t]+([0-9a-f]{8})[ \t]+lui[ \t]+(\w+),0x([0-9a-f]{1,5})$", re.M)
    instruction = re.compile(r"([0-9a-f]+):\s+([0-9a-f]{4}(?:[0-9a-f]{4})?)\s+([\w.]+)(?:\s+(.+))?")
    registers = ("zero ra sp gp tp t0 t1 t2 s0 s1 a0 a1 a2 a3 a4 a5 a6 a7 "
                 "s2 s3 s4 s5 s6 s7 s8 s9 s10 s11 t3 t4 t5 t6").split()

    def transfer(op):
        op = op.removeprefix("c.")
        return op.startswith(("b", "j", ".")) or op in ("call", "tail", "ret", "mret", "sret", "uret", "ecall", "ebreak")

    def annotate(body):
        # A scheduled argument setup may separate the words. Stop at a gap,
        # a use or definition of rd, or an edge into or out of the sequence.
        starts = {}
        for match in upper.finditer(body):
            pc, word, reg, high = match.groups()
            address = int(high, 16) << 12
            rd = (int(word, 16) >> 7) & 31
            if (address in targets and rd and reg == registers[rd]
                    and int(word, 16) == (address | rd << 7 | 0x37)):
                starts[int(pc, 16)] = reg, rd, targets[address]
        if not starts:
            return body

        lines = body.split("\n")
        code = [instruction.fullmatch(line) for line in lines]
        entries = set()
        for row in code:
            if row and transfer(row[3]) and row[4]:
                # A direct target can follow a register, or # for a resolved jalr.
                dest = re.search(r"(?:^|[,\s])(?:0x)?([0-9a-f]+)(?:\s+<|$)", row[4])
                if dest:
                    entries.add(int(dest[1], 16))
        for i, row in enumerate(code):
            if not row or (pc := int(row[1], 16)) not in starts:
                continue
            reg, rd, annotation = starts[pc]
            aliases = {reg, f"x{rd}"}
            if reg == "s0":
                aliases.add("fp")
            pc += 4
            for j in range(i + 1, len(code)):
                step = code[j]
                if not step or int(step[1], 16) != pc or pc in entries or transfer(step[3]):
                    break
                word, op, args = step.groups()[1:]
                if op == "mv" and args == f"{reg},{reg}":
                    # An overlapping next PC contradicts a four-byte ADDI.
                    if j + 1 < len(code) and code[j + 1] and int(code[j + 1][1], 16) < pc + 4:
                        break
                    if len(word) == 8 and int(word, 16) == (rd << 15 | rd << 7 | 0x13):
                        lines[j] += annotation
                    break
                if aliases.intersection(re.findall(r"\w+", (args or "").partition("#")[0])):
                    break
                pc += len(word) // 2
        return "\n".join(lines)

    return {name: annotate(body) if "lui" in body and "mv" in body else body
            for name, body in blocks.items()}


def resident_rasters(release, traces, frames, one, anon):
    if release:
        # ResidentImageFrame.cpp:58 is inlined twice. The first strip
        # is prepared by the operation visitor, later strips by feed.
        rasters = {n for n, calls in traces.items() if any(
            "ResidentImageFrame.cpp:58" in line for _, _, lines in calls for line in lines)}
        require(rasters == {one("ResidentImageFrame::feed("), one(anon + "physicalRenderOperation(",
                "::_FUN(void*, PresentationRows&)")} and sorted(frames[n] for n in rasters) == [96, 208],
                f"Changed resident paint calls: {rasters}")
        return rasters
    return {one("ResidentImageFrame::raster(")}


def qualify(out, prefix, native=False, in_memory=False, locations=None, source_root=None):
    """Measure every stored replay. An in-memory run leaves out font files and Indic shaping."""
    work = out / "stack/candidate/default"
    data = json.loads((out / "simple-screen-stack.json").read_bytes())
    physical = json.loads((out / "sleep/RESULT.json").read_bytes())
    require(data["elf"] == physical["elf_sha256"], "Mixed replay images")
    require(digest(work / "firmware.elf") == data["elf"], "Stale replay ELF")
    rows = data["routes"]
    functions, direct, _, blocks = graph(work)
    nm = (work / "symbols.txt").read_text().splitlines()
    references = function_references(functions, blocks, nm)
    frames = {n: r["frame"] for n, r in functions.items()}
    polygon_sort(blocks, direct, [(ROOT / path).read_text() for path in POLYGON_SOURCES])
    native_refs = {}
    if native:
        slots, native_refs = native_bindings(functions, blocks)
    else:
        slots = bindings(POLICY.read_text().splitlines(), frames)
        receipts = {"popup": popups.split_slots(slots)}
        # OwnedPresentation::visit dispatches these through their own table.
        kept_ports = {kind: set(slots.pop(kind, {}).values()) for kind in (kept_routes.PORT, kept_routes.RELEASE)}
    rust_lists = {} if native else list_frame.register(slots, frames, direct)
    page = "xp_epub_page_replay" in frames and not native
    if page:
        reader.check_sources()
        xtc_page.check_sources()
        reader.check_slots(slots)
        dictionary.check_sources()
        dictionary.check_slots(slots)
        toolbar.check_sources()
        toolbar.check_slots(slots)
        viewer_page.check_slots(slots, composed="xp_viewer_paint" in frames)
    # A stored visitor is an argument of its caller's replay, not an owner to
    # dispatch. Its frames count inside the owner's chain, checked below.
    symbols = {name for kind, group in slots.items() if kind != USE for name in group.values()}
    composed = "xp_viewer_paint" in frames
    joined = not native and bool(set(owners.JOINED.values()) & frames.keys())
    if joined:
        owners.check_joined_slots(slots)
        owners.check_sources()
        owners.check_joined_sources()
        receipts |= joined_bindings(functions, blocks, (work / "firmware.elf").read_bytes())
        if rust_lists:
            receipts[list_frame.OWNER] = list_frame.check_table(functions, blocks, (work / "firmware.elf").read_bytes())
    traces = indirect_sites(blocks, locations or Reader(work / "firmware.elf", prefix))
    # The end of a book is refreshed with the display operation of the reader, below.
    ends = {n for n in rust_lists if n.endswith(("::present_end", "::render_end"))}
    list_refreshers = list_frame.refreshers(rust_lists - ends, direct, traces) | ends
    sites = inventory(slots, traces, native)
    copies = None if native else list_frame.Copies(functions, direct, blocks, (work / "firmware.elf").read_bytes(), traces)
    if rust_lists:
        receipts[list_frame.KIT] = copies.check(slots[REPLAY])
    chapters = {}  # Direct picker entries, not stored slots.
    kept_slots, kept_ends = set(), {}
    proof = []

    @cache
    def one(start, end=None):
        matches = [n for n in frames if n.startswith(start) and
                   (n.endswith(end) if end else "::{lambda" not in n)]
        require(len(matches) == 1, f"Expected one {start} ... {end}: {matches}")
        return matches[0]

    if joined:
        image = Image(work, prefix)
    restored = {(r["caller"], r["callee"]) for r in data["restored"]}
    size = costs(frames, restored)

    def bind(caller, target, source, verified=None):
        if verified is None:
            pcs = [pc for pc, _, loc in traces[caller] if any(source in l for l in loc)]
        else:
            pcs = verified
            require(set(pcs) <= {pc for pc, _, _ in traces[caller]}, f"Missing verified call in {caller} at {source}")
        require(pcs and target in frames, f"Missing {source}: {caller} -> {target}")
        proof.append(dict(caller=caller, target=target, source=source, pcs=pcs))
        return target

    def find(kind):
        return {n for n in sites if any(s["kind"] == kind for s in sites[n])}

    app = "xp_ffi::app::"
    anon = "(anonymous namespace)::"
    if page:
        # The label update uses the same application refresh as a list.
        services, = {n for r in rows.values() if "xp_display_execute_source" in r["chain"]
                     for n in r["chain"] if n.startswith("rustAppResources(")}
        page = reader.Reader(functions, blocks, (work / "firmware.elf").read_bytes(), one, bind, direct,
                             traces, services, work, gh_release=data.get("gh_release", False))
        receipts["EpubPage"] = page.evidence
        shown = dictionary.Dictionary(functions, references, (work / "firmware.elf").read_bytes(), one, bind, traces,
                                      page, work)
        receipts["DictionaryPage"] = shown.evidence
        receipts["Toolbar"] = toolbar.evidence(functions, references, (work / "firmware.elf").read_bytes(), nm)
    if joined:
        frozen_band = page.native.band if composed else one("ListBandPresentation::Frozen::band(")
        frozen_release = page.native.release if composed else one("ListBandPresentation::releaseDetachedRows(", "#1}::_FUN(void*)")
        for caller, group in sites.items():
            for site in group:
                if site["mode"] == "option":
                    # white.rs passes only its own two tables to rows::deliver.
                    site["targets"] = [bind(caller, app + "epub::option_popup::white::band", "option_popup/rows.rs:")]
        owners.check_joined_sites(sites)
    callers = task_callers(direct, traces, one, bind)
    replay = find(REPLAY)
    # Guard against a stripped or newly unrecognised inlined site. The
    # actual set can grow without changing this floor or the target set.
    for start in ("xp_native_sleep_capture", "SerialScreenshotState writeSerialScreenshot",
                  "rustEpubResources(", "ScreenshotUtil::withSource(", popups.ABOVE, popups.REDRAW, popups.CAPTURE):
        require(any(n.startswith(start) for n in replay), f"Missing stored replay in {start}")
    capture = popups.CAPTURE
    # A new popup keeps the root below the last one, never another popup (overlay.rs: begin).
    owned = one("OwnedPresentation::visit(")
    popup = popups.ROWS
    bind(owned, popup, "PresentationSource.h:")
    require(capture in direct[popup], "Popup rows no longer capture their parent")
    live = {n for n in replay if any(s["mode"] == "visit" for s in sites[n])}
    visitors = {}
    for n in sorted(live):
        if n in VISITS:
            visitors[n] = slots[USE][VISITS[n]]
            ref = f'# {functions[visitors[n]]["address"]} <{visitors[n]}>'
            require(ref in references[n], f"Missing visitor argument in {n}")
            continue
        start = anon + "physicalRenderOperation(" if n.startswith("rustEpubResources(") else n.split("::{lambda")[0]
        visitor = one(start, "::_FUN(void*, PresentationRows&)")
        require("<" + visitor + ">" in references[n], f"Missing visitor initializer in {n}")
        visitors[n] = visitor

    transfer = one("<xp_ffi::app::sleep_device::Device as xp_ui::boot::sleep::Host>::transfer")
    present = app + "scene::list::present"
    feed, = find(FEED)
    sources = {present, transfer, "xp_native_sleep_gray_base"}
    if page:
        sources |= {xtc_page.UPLOAD, xtc_page.SHOW}  # A drawn XTC page and its error page.
    sources |= list_refreshers
    entries = replay | sources | {n for n in sites if any(s["mode"] == "sleep" for s in sites[n])}
    # Also extend every selected route already crossing a frozen operation,
    # including native dictionary and option popup routes.
    entries.update(set(sites).intersection(n for row in rows.values() for n in row["chain"]))
    snapshot = popups.PREPARE
    entries.update((snapshot, popups.RECORD, popups.LABELS, popups.SEND, popups.PAINT, popups.RESET,
                    popups.SHOW, popups.SUBMIT))
    # With no previous screen, replace enters immediately. The regular
    # drain prefixes miss the boot splash and the sleep bootstrap recheck.
    boot = ("vPortTaskWrapper", "loopTask(void*)", "setup()", "ActivityManager::goToBoot()",
            one(anon + "navigate("), one(anon + "send(XpAppEvent"), "xp_app_event",
            "<xp_ffi::app::App>::navigate", "<xp_ffi::app::App>::replace")
    sleep = next(task_chain(r) for r in rows.values() if "xp_app_event" in r["chain"]
                 and "ActivityManager::goToSleep(bool)" in r["chain"])
    sleep = sleep[:sleep.index("xp_app_event")+1]
    install = (one("<xp_ui::app::Application<xp_ffi::app::Owner>>::replace::", "App>"),
               "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::enter")
    immediate = []
    for chain, entry in [(boot, "<xp_ffi::app::startup::Startup>::enter"),
                         (sleep, "<xp_ffi::app::sleep_device::Screen>::enter")]:
        suffix = (*install, entry)
        check = chain[1:] if chain == boot else chain[-1:]
        for a, b in zip(check + suffix, (check + suffix)[1:]):
            require(b in direct[a], f"Missing immediate entry {a} -> {b}")
        immediate.append(chain + suffix)
    paths = prefixes(rows, callers, replay if native else entries, immediate)

    # Text Settings also submits through option_popup/rows.rs. It is absent
    # from the old prefixes.
    option = owners.OPTION
    require(popups.ABOVE in direct[option], "Changed option submission")
    ask = (option, popups.ABOVE)
    text_path = ("vPortTaskWrapper", "ActivityManager::renderTaskTrampoline(void*)",
                 "ActivityManager::renderTaskLoop()", "xp_app_render", owners.TEXT, owners.TEXT_POPUP)
    require(any(task_chain(r)[:4] == text_path[:4] for r in rows.values()), "Missing render task prefix")
    for a, b in zip(text_path[2:], text_path[3:]):
        require(b in direct[a], f"Missing Text Settings option edge {a} -> {b}")
    require(option in direct[owners.TEXT_POPUP], "Missing Text Settings option submission")
    paths[popups.ABOVE].append(("render", (*text_path, *ask)))

    if joined:
        # settings/section.rs:303-305 reuses the text popup submission
        # but lends a different receipt (section/paint.rs:23-46).
        section = one("<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::render")
        section_path = (*text_path[:4], section, owners.SECTION, owners.TEXT_POPUP)
        for a, b in zip(section_path[3:], section_path[4:]):
            require(b in callers[a], f"Missing Settings option edge {a} -> {b}")
        paths[popups.ABOVE].append(("render", (*section_path, *ask)))
        for caller in owners.KO_OPTIONS:
            path = (*text_path[:4], caller, owners.TEXT_POPUP)
            for a, b in zip(path[3:], path[4:]):
                require(b in callers[a], f"Missing KO option edge {a} -> {b}")
            paths[popups.ABOVE].append(("render", (*path, *ask)))

    # Join the checked display HAL chain at refresh. The gray base can also fall
    # back to displayBuffer. Retain both X3 controllers and all caller frames.
    upload = display_routes.UPLOAD
    refresh = next(r["chain"] for r in rows.values() if upload in r["chain"])
    start = next(i for i, n in enumerate(refresh) if n.startswith("rustAppResources("))
    refresh = refresh[start:refresh.index(upload)+1]
    to = longest_direct(direct, size)
    deepest, controllers = display_routes.controllers(
        direct, blocks, traces, functions, (work / "firmware.elf").read_bytes(), feed, bind, to, size)
    display = deepest[1:]
    gray_via = ("GfxRenderer::displayGrayscaleBase(", "HalDisplay::displayGrayscaleBase(")
    release = data.get("gh_release", False)
    if not native:
        bind(present, refresh[0], "list.rs:328" if joined else "list.rs:389")
        bind(transfer, refresh[0], "sleep_device.rs:245")
        for refresher in sorted(list_refreshers - ends):
            bind(refresher, refresh[0], "")  # The call of show() has no line of its own.
        if page:
            bind(xtc_page.SHOW, refresh[0], "list.rs:328")
            bind(xtc_page.UPLOAD, refresh[0], "xtc/page.rs:71")
        dispatch = refresh[refresh.index("xp_hal_display_refresh")+1]
        gray = "xp_native_sleep_gray_base"
        buffer = one("freeink::FreeInkDisplay::displayBuffer(")
        gray_driver = one("freeink::RustPanelDriver::beginGrayscale(")
        base_name = "freeink::FreeInkDisplay::displayGrayscaleBase(freeink::GrayscaleMode"
        if data.get("gh_release"):
            # HalDisplay.cpp:67 folds the base operation into dispatch.
            # Retain both the inverted fallback and the line 1110 call.
            gray_base = dispatch
            require(frames[dispatch] == 80 and frames[gray_driver] == 96 and buffer in direct[dispatch]
                    and any(stack[0].startswith(base_name) and "FreeInkDisplay.cpp:1110" in loc[0]
                            for _, stack, loc in traces[dispatch]), "Changed inline gray base")
            bind(dispatch, gray_driver, "FreeInkDisplay.cpp:1110")
            via = [dispatch]
        else:
            gray_base = one(base_name)
            require(gray_base in direct[dispatch] and buffer in direct[gray_base], "Changed gray base fallback")
            bind(gray_base, gray_driver, "FreeInkDisplay.cpp:")
            via = [dispatch, gray_base]
        gray_refresh = [*to(gray, "xp_hal_display_refresh", *gray_via)[1:], *via, *refresh[refresh.index(buffer):]]
        require(refresh[-2] in direct[gray_driver], "Changed grayscale driver")
        gray_direct = [*gray_refresh[:gray_refresh.index(gray_base)+1], gray_driver, *refresh[-2:]]
        if page:
            # The dialog over a dictionary page uses the same application refresh.
            shows = dictionary.PRESENT
            bind(shows, refresh[0], "publication_physical.rs:64")
            for task, path in prefixes(rows, callers, {shows}, immediate)[shows]:
                paths.setdefault(feed, []).append((task, (*path, *refresh, *display)))
        for n in sorted(sources - ends):
            # page.rs base() and the gray pass use the same renderer services.
            tail = max((gray_refresh, gray_direct), key=size) if n == gray else refresh
            if page and n == xtc_page.UPLOAD:
                tail = max((refresh, gray_refresh[1:], gray_direct[1:]), key=size)
            for task, path in paths[n]:
                # startup.rs:81-97,123-136. Only synchronous splash entry
                # installs the list feed. Crash rendering shares present().
                if n != present or task == "loop":
                    paths.setdefault(feed, []).append((task, (*path, *tail, *display)))

        # Follow the already checked upload prefixes as well. A future route
        # may reach the display without going through either of today's installers.
        for task, path in prefixes(rows, direct, {upload})[upload]:
            paths[feed].append((task, path + display))

        if joined:
            # The panel may still owe the baseline of a toolbar. The next
            # display call writes it from the stored feed and then gives the
            # update back (FreeInkDisplay.cpp: finishResidentBaseline).
            finish = one(toolbar.FINISH)
            driver = one("freeink::RustPanelDriver::displayFinish(")
            bind(finish, driver, "FreeInkDisplay.cpp:660")
            operation = reader.leaves(work)["render_physical_operation"]
            drawing = {n for n, calls in traces.items() if any("epub/render_physical.rs:40" in l for _, _, loc in calls for l in loc)}
            for n in sorted(drawing):
                bind(n, operation, "epub/render_physical.rs:40")
            # Three more callers sit below another stored call, so no direct prefix
            # leads to them. Two never show a toolbar, and the check of the release
            # below covers the bytes that they could add to their own refresh. The
            # screenshot settles the baseline when it installs its border, before
            # its cleanup (app/scene/shown.rs: flash).
            unlinked = {n for n in drawing if n.startswith((app + "viewer::device::operation",
                                                            app + "epub::render_resources::renderer::bands::paint::<",
                                                            app + "screenshot::feedback"))}
            require(len(unlinked) == 3, f"Review unlinked display calls: {unlinked}")
            drawing -= unlinked
            above = prefixes(rows, callers, drawing | {finish, toolbar.SESSION + "prepare_toolbar"})
            strip = ("GfxRenderer::writeGrayscalePlaneStrip(", "HalDisplay::writeGrayscalePlaneStrip(")
            if not release:
                strip += ("freeink::FreeInkDisplay::writeGrayscalePlaneStrip(",)
            sync = "freeink::FreeInkDisplay::syncPendingAsync("
            settle = to(operation, finish, *strip, sync)
            hal = "xp_hal_display_refresh"
            redraw = (*to(operation, hal, *gray_via), *refresh[refresh.index(hal) + 1:], *display)
            paths[finish] = above[finish] + [(task, path + settle) for n in drawing for task, path in above[n]]
            finish_upload = to(driver, upload, "freeink::RustPanelDriver::invoke(")
            for task, path in paths[finish]:
                paths[feed].append((task, (*path, *finish_upload, *display)))
            for n in sorted(ends):
                draws = drawing & set(reachable(direct, [n])) - {n}
                require(draws, f"Missing the display operation of {n}")
                for ask in [to(n, target)[1:] for target in sorted(draws)]:
                    paths[feed] += [(task, (*path, *ask, *redraw)) for task, path in paths[n]]
            # A new toolbar installs its feed, then the reader asks for the refresh.
            ask = to(toolbar.SESSION + "prepare_toolbar", toolbar.SESSION + "render_operation",
                     toolbar.SESSION + "push_overlay_refresh")[1:]
            for task, path in above[toolbar.SESSION + "prepare_toolbar"]:
                paths[feed].append((task, (*path, *ask, *redraw)))

        # The popup can read the captured parent again during upload. The
        # capture and preparation frames have returned by the time it does so.
        list_feed = "xp_viewer_composed_feed" if composed else one("ListBandPresentation::feed(")
        paint_rows = page.raster if composed else one("ListBandPresentation::paintRows(")
        underlay = popups.PAINT
        bind(popups.SEND, popups.FAST, "overlay.rs:")
        bind(popups.FAST, refresh[0], "popup.rs:")
        bind(feed, list_feed, "display.rs:")
        bind(feed, popups.FEED, "display.rs:")
        require(paint_rows in direct[list_feed]
                and underlay in direct[popups.FEED], "Popup upload changed")

        for task, path in paths[popups.SEND]:
            require(path[-2] == popups.SHOW, f"Review the sender of a popup: {path[-2]}")
            paths[underlay].append((task, (*path, popups.FAST, *refresh, *display, popups.FEED, underlay)))

    if joined:
        # A repeatable popup propagates the release to the parent, then
        # rebuilds it on the next sleep prepare. Neither the original
        # capture nor the pixel-release frame remains on that stack.
        operation = popups.OPERATIONS
        reset = popups.RESET
        popup_ops = {
            "prepare": [(operation["prepare"], snapshot), (operation["prepare"], snapshot, popups.RECORD),
                        (operation["prepare"], snapshot, popups.RECORD, popups.LABELS)],
            "releasePixels": [(operation["releasePixels"],)],
            "release": [to(operation["release"], reset, "core::ptr::drop_glue::")],
            "band": [(operation["band"], underlay)],
        }
        for tails in popup_ops.values():
            for tail in tails:
                for a, b in zip(tail, tail[1:]):
                    require(b in direct[a], f"Changed popup layer: {a} -> {b}")
        for n, group in sites.items():
            for site in group:
                if site["mode"] == "sleep" and site["kind"] in popup_ops:
                    for tail in popup_ops[site["kind"]]:
                        proof.append(dict(caller=n, target=tail[0], source=site["source"][0], pcs=[site["pc"]]))
                        for task, path in paths[n]:
                            paths.setdefault(tail[-1], []).append((task, path + tail))
        serial, = [n for n in replay if n.startswith("SerialScreenshotState writeSerialScreenshot")]
        for task, path in paths[serial]:
            for kind in ("band", "release"):
                for tail in popup_ops[kind]:
                    paths.setdefault(tail[-1], []).append((task, path + tail))

    # During a live visit the visitor runs below the replay frame. Its paint
    # callback can be called by either the first strip or the resident upload.
    list_delivery = page.native.deliver if composed else one("ListBandPresentation::deliver(")
    # Only a native screen of release 3 calls the generic delivery.
    require(native or not any(n.startswith("PresentationSource::deliver(") for n in frames), "Review a native delivery of rows")
    rows_delivery = one("PresentationSource::deliver(") if native else None
    record = viewer_page.COMPOSED + "resource" if composed else one("ListBandPresentation::recordList(", "unsigned char const*, unsigned int)")
    freeze = {}
    prepare = "xp_native_simple_band_prepare" if native else "xp_native_viewer_prepare"
    bind("xp_ui_plan_scene", record, "ui_plan.rs:1575" if joined else "ui_plan.rs:1556")
    if native:
        end = "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)"
        # The native copy of a list. The Rust list frame has its own (list_frame.py: Copies).
        copied_list = one(anon + "SleepList::freeze(")
        capture_list = one("captureSleepList(")
        freeze["Message"] = one(anon + "MessagePresentation::replay(", end)
        freeze["Crash"] = one(anon + "StartupLabels::freeze(")
        freeze["Qr"] = copied_list
        freeze["Splash"] = one("BootSplashPresentation::prepareRows(", end)
        arms = {}
    else:
        arms = {}
        if composed:
            freeze[viewer.UNDERLAY] = record
            freeze[viewer_page.ERROR] = viewer_page.SCENE + "resource"
        elif viewer.SLOT in slots[REPLAY]:
            # The base below a viewer popup is an image or the confirmation dialog.
            arms[viewer.UNDERLAY] = {one("viewer::prepare(")}
            freeze[viewer.UNDERLAY] = one("xp_confirmation_freeze", viewer.FRAME)
            if page:
                scene = "viewer::(anonymous namespace)::composeScene("
                arms[viewer_page.ERROR] = arms[viewer.UNDERLAY]
                freeze[viewer_page.ERROR] = one(scene, viewer.FRAME)
        if joined:
            dialogs = dialog_routes.Routes(direct)
            picker = xtc.Routes(direct, one)
        for choices in arms.values():
            require(choices <= direct[prepare], f"Missing replay arm {choices - direct[prepare]}")
        bind("xp_ui_plan_scene", splash_text.RECORD, "ui_plan.rs:1558" if joined else "ui_plan.rs:1556")
    if not composed:
        for callback in freeze.values():
            bind(record, callback, "ListBandPresentation.cpp:")
    walk = None
    if not native:
        walk = text_logs.Walk(functions, direct, blocks, traces, physical, data["task_logger_bytes"],
                              text_logs.reader((work / "firmware.elf").read_bytes()), resident=in_memory)
        selected = json.loads((work / "selected-production-chains.json").read_bytes())
        require(selected["elf_sha256"] == data["elf"], "Mixed text paint images")
        (out / "shaper-functions.json").write_text(json.dumps(dict(elf=data["elf"], frames=walk.shaper()),
                                                              sort_keys=True) + "\n")
        deeper = text_logs.screens(walk, selected["routes"], rows, size)
        name = "text-paint-resident.json" if in_memory else "text-paint-stack.json"
        (out / name).write_text(json.dumps(dict(elf=data["elf"], routes=deeper), sort_keys=True) + "\n")
    terminal = shared_terminals(data, physical, frames, size, direct, walk)
    dictionary_endings = dictionary.endings(data, walk, size) if page else {}

    splash_edges = {}
    file_edges = {}
    if image_files.SCALAR in direct:
        image_files.check_sources()
        plain = image_files.children(direct)
        file_edges[image_files.SCALAR, image_files.SWITCH] = continuations(
            image_files.SWITCH, lambda n: plain if n == image_files.SWITCH else direct[n], terminal, size, set())[None]
    picture = {}
    if page:
        file, book = resident_decode.endings(frames, direct, traces, terminal, walk, size, rows, work, continuations,
                                             source_root)
        # The decoder reads the book itself only after the picture file was lost. The
        # in-memory measurement leaves that case out, like a font file.
        used = file if in_memory else max(file, book, key=lambda pair: size(pair[0]) + pair[1])
        dictionary_endings[resident_decode.START] = {None: used}
        picture = {name: dict(chain=chain, total=size(chain) + extra) for name, (chain, extra) in
                   (("picture_file", file), ("book_file", book))}
        file_edges |= page_scan.edge(direct, lambda n, outgoing: continuations(
            n, outgoing, terminal, size, set(), None, dict(file_edges))[None])
    if not native:
        def descend(n):
            return continuations(n, direct.__getitem__, terminal, size, set())[None]

        paint_paths = splash_text.paint_paths(direct, blocks, traces, terminal, descend, files=not in_memory,
                                              release=data.get("gh_release", False))
        splash_edges[splash_text.RECORD, splash_text.DRAW], splash_proof = splash_text.choose(paint_paths, size, blocks)
        proof.append(dict(caller=splash_text.FACE, target=splash_text.GLYPH, source="textm/native.rs:702",
                          pcs=[pc for pc, _, _ in traces[splash_text.FACE]]))

    screenshot = app + "screenshot::"
    visit = screenshot + "visit"
    encode = screenshot + "encode"
    file = one("ScreenshotUtil::withFile(")
    rasters = resident_rasters(data.get("gh_release"), traces, frames, one, anon)
    paint = page.native.paint if composed else one(f"ListBandPresentation::{'lendRows' if native else 'deliver'}(", "::_FUN(void*, unsigned char*, int, int)")
    popup_action = page.list_action if composed else one("ListBandPresentation::popup(void*")
    handlers = defaultdict(set)

    def callback(a, b, source):
        handlers[a].add(bind(a, b, source))

    joined_edges = defaultdict(lambda: defaultdict(set))
    if joined:
        def edge(group, a, b, source):
            joined_edges[group][a].add(bind(a, b, source))

        stamp = record if composed else one("ListBandPresentation::stamp(")
        validate = viewer_page.COMPOSED + "valid" if composed else one("ListBandPresentation::recordList(", "::_FUN(void*, unsigned long, unsigned long)")
        # The live Home and its sleep copy record the same artwork.
        thumbnail = home_thumbnail(functions, work)
        art, own_leaf = app + "home::bands::art::record", app + "scene::list::leaves::draw"
        require(any(c["name"] == "xp_ui_plan_image" for c in functions[art]["calls"]),
                "Missing direct Home icon recording")
        for group in ("Home", list_frame.KIT):
            edge(group, one("<" + app + "home_thumbnail::Bitmap as ", "::rows"),
                 one(app + "home_thumbnail::record::<", "{closure#0}"), "home_thumbnail.rs:")
            edge(group, app + "home_books::thumbnail", thumbnail, "home_books.rs:429")
            edge(group, thumbnail, "<xp_ffi::app::resources::Text>::receive::sink",
                 "RustAppResources.cpp:229")
            edge(group, own_leaf, app + "home::bands::art::detached", "scene/list/leaves.rs:")
        bound = {pc for r in proof if r["caller"] == art for pc in r["pcs"]}
        require({pc for pc, _, _ in traces[art]} == bound, "Unbound Home art callback")
        # DetailsRaster.cpp now calls the single format selector directly.
        if data.get("gh_release"):
            # ImagePipeline.h:63 is folded into DetailsRaster.cpp.
            decoder = "xp_picture_render"
            require(frames["xp_native_details_cover"] == 240 and frames[decoder] == 176
                    and "xp_book_image_decoder" in direct["xp_native_details_cover"], "Changed Details selector")
        else:
            decoder = one("ImageToFramebufferDecoder::decodeToFramebuffer(")
        require(decoder in direct["xp_native_details_cover"], "Missing direct Details decoder")

        # koreader_view.rs asks the screen for the text of each field.
        labels = {"KoSettings": "ko_settings", "ManualSync": "epub::manual_sync", "Catalog": "catalog::device"}
        for group, module in labels.items():
            edge(group, app + "koreader_view::paint::text", app + module + "::paint::text", "koreader_view.rs:")

        dialogs.bind(edge, page and copies.lent(reader.ROWS))
        picker.bind(edge, refresh[0])
        bars = toolbar.Routes(functions, direct, traces, one, bind, reader.leaves(work),
                              page.native.detach if composed else one("ListBandPresentation::releaseDetachedRows("), reader.ROWS, reader.ROW_SLOTS,
                              visitors.values(), blocks)

    if viewer.UNDERLAY in freeze:
        viewer_edges = defaultdict(set)
        for group, caller, target, source in viewer.bindings(frames, traces, source_root):
            (joined_edges[group] if group else handlers)[caller].add(bind(caller, target, source))
            viewer_edges[caller].add(target)
        viewer.check(direct, traces, viewer_edges)
        viewer.private(blocks)
        viewer_unused = viewer.packed(direct, viewer_edges)
        viewer_bridge, = (None,) if composed else arms[viewer.UNDERLAY]
        if composed:
            for group in (viewer.UNDERLAY, viewer_page.ERROR):
                edge(group, "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
                # The confirmation validates and records its four borrowed labels
                # directly. Only a diagnostic lends the two Paint callbacks.
                if group == viewer.UNDERLAY:
                    continue
                check = "valid"
                if traces[validate]:
                    edge(group, validate, viewer_page.SCENE + check, "composed.rs:")
                else:
                    # LLVM can outline the call through Paint.resource_valid.
                    site, = direct[validate]
                    require(site.startswith("OUTLINED_FUNCTION_") and re.search(
                        r"\blw\s+a0,0\(a0\)\n\w+:\s+\w+\s+jalr\s+a3", blocks[site])
                        and re.search(r"\blw\s+a3,12\(a0\)", blocks[validate]),
                        "Changed viewer validation call")
                    pc, = [pc for pc, _, _ in traces[site]]
                    proof.append(dict(caller=site, target=viewer_page.SCENE + check, source="composed.rs:", pcs=[pc]))
                    joined_edges[group][site].add(viewer_page.SCENE + check)
                edge(group, stamp, freeze[group], "composed.rs:")
        else:
            edge(viewer.UNDERLAY, paint_rows, "xp_viewer_page_logical", "ListBandPresentation.cpp:217")
            for painter in [n for n in frames if n.startswith("xp_confirmation_freeze")
                            and n.endswith("::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")]:
                edge(viewer.UNDERLAY, stamp, painter, "ListBandPresentation.cpp:44")
            require(joined_edges[viewer.UNDERLAY][stamp], "Missing confirmation footer painter")
            if page:
                # viewer/device/diagnostic.rs lends its two callbacks for one record.
                scene_valid = one(scene, "::_FUN(void*, unsigned long, unsigned long)")
                edge(viewer_page.ERROR, "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
                edge(viewer_page.ERROR, validate, scene_valid, "ListBandPresentation.cpp:162")
                edge(viewer_page.ERROR, scene_valid, viewer_page.SCENE + "valid", "ViewerBands.cpp:54")
                edge(viewer_page.ERROR, stamp, viewer_page.SCENE + "resource", "ListBandPresentation.cpp:44")
    callback(visit, file, "app/screenshot.rs:")
    callback(file, encode, "ScreenshotUtil.cpp:")
    callback(encode, one("ScreenshotUtil::paint("), "app/screenshot.rs:186")
    if native:
        callback("<xp_ui::boot::view::View>::centered", one("BootSplashPresentation::textWidth("), "view.rs:")
    else:
        callback("<xp_ui::boot::view::View>::centered", app + "startup::build::{closure#0}", "view.rs:")
    for name in frames:
        if native and name.startswith(anon + "QrPresentation::describe(") and name.endswith("SleepListLeaf const&)"):
            callback(one("freezeListLeaf("), name, "SleepListSource.cpp:")
    resident = one("ResidentImageFrame::feed(")
    bind(feed, resident, "display.rs:")
    cleanup = one("HalDisplay::cleanupGrayscaleBuffers(")
    cleanup_native = one("freeink::FreeInkDisplay::cleanupGrayscaleBuffers(")
    cleanup_driver = one("freeink::RustPanelDriver::cleanupGrayscaleBuffers(")
    bind(cleanup_native, cleanup_driver, "FreeInkDisplay.cpp:")
    require(cleanup_native in direct[cleanup] and refresh[-2] in direct[cleanup_driver], "Changed cleanup")
    resident_paths = [(*refresh, *display, resident), (cleanup, cleanup_native, cleanup_driver, *refresh[-2:], *display, resident)]
    resident_edges = {a: b for path in resident_paths for a, b in zip(path, path[1:])}
    # Both visitors of app/scene/shown.rs hold its frame while the panel reads it.
    physical_calls = reader.leaves(work)
    render_operation, lend = physical_calls["render_physical_operation"], physical_calls["display_source"]
    reserve = platform_names.BUFFER_ALLOCATE
    release_strip = platform_names.BUFFER_DROP
    redraw_rows, freed = slots[USE][REDRAW_ROWS], one("core::ptr::drop_glue::<xp_ffi::app::scene::shown::Frame>")
    shown_visits = {redraw_rows} | {v for v in visitors.values() if v.startswith("ScreenshotUtil::")}
    bind(feed, SHOWN_FEED, "display.rs:")
    border = screenshot + "feedback"
    for caller in (border, redraw_rows):
        callback(caller, refresh[0], "scene/shown.rs:")
        require(reserve in direct[caller], f"Missing strip allocation in {caller}")
    callback(redraw_rows, lend, "epub/render_physical.rs:")
    callback(border, render_operation, "epub/render_physical.rs:")
    leaves = json.loads((work / "linked-epub-leaves.json").read_bytes())["leaves"]
    decoded = _tool(prefix, "readelf", "--debug-dump=decodedline", "--wide", work / "firmware.elf")
    if release:
        entries = detach_tail(freed, direct, blocks, leaves, decoded)
    else:
        callback(freed, lend, "epub/render_physical.rs:")
        entries = direct_detaches(blocks, leaves, decoded)
    for entry in entries:
        caller = entry["caller"]
        handlers[caller].add(bind(caller, entry["target"], entry["source"], verified=entry["pcs"]))
    require(release_strip in direct[freed], f"Missing strip release in {freed}")
    # Its value 1 never asks the shown source again (RustEpubResources.cpp: XP_EPUB_RENDER_CLEANUP).
    require("cleanup.value = 1;" in (ROOT / "rust/crates/xp-ffi/src/app/scene/shown.rs").read_text(),
            "Changed cleanup of the screenshot border")
    clean = to(render_operation, cleanup, "GfxRenderer::setRenderMode(")
    clean = dict(zip(clean, clean[1:]))
    for visitor in visitors.values():
        bind(list_delivery, visitor, "composed.rs:" if composed else "ListBandPresentation.cpp:119" if not native else "ListBandPresentation.cpp:419")
        if rows_delivery:
            bind(rows_delivery, visitor, "PresentationSource.h:133")
        if visitor.startswith("ScreenshotUtil::"):
            callback(visitor, visit, "ScreenshotUtil.cpp:")

    # A live source draws the popup below its own route.
    callback(popups.POPUP_VISIT, popup_action, "overlay.rs:")
    popup_facts = one("rustAppResources(", "{lambda(XpAppPopupFacts*)#1}::_FUN(XpAppPopupFacts*)")
    for caller, line in ((app + "popup::label", "popup.rs:"), (app + "popup::record_bar", "popup.rs:"),
                         (popups.OVER + "bounds", "overlay.rs:")):
        callback(caller, popup_facts, line)
    source = popups.DIALOG_SOURCE
    callback(source + "begin", one("ReaderOptionAccess::start("), "option_popup.rs:")
    callback(source + "row", one("ReaderOptionAccess::hit("), "option_popup.rs:")
    for target in ("open(", "borrow("):
        callback(popups.DIALOG_PAINT, one("ReaderOptionAccess::" + target), "option_popup")
    callback(popups.DIALOG_PAINT, one("rustAppResources(", "{lambda(XpAppTheme*, XpUiUtilityFacts*)#1}::_FUN(XpAppTheme*, XpUiUtilityFacts*)"),
             "option_popup/saved.rs:")
    frame_capture = viewer_page.FRAME_BODY + "capture" if composed else popups.RECORD_LIST
    item = frame_capture + "::{closure#0}" if composed else popups.LIST_ITEM
    items = {popups.LABELS: popups.LAYER_ITEMS, frame_capture: item}
    list_uploads = {}
    if rust_lists:
        items[list_frame.RECORD] = list_frame.ITEM
        list_frame.bind(edge, callback, popup_facts, copies, aliases(work, functions.values()))
        reader_lists = kept_routes.ReaderLists(direct, traces, bind)
        copies.bind(edge, callback, reader.leaves(work)["render_orientation"],
                    {slot.partition(".")[0]: name for slot, name in slots[REPLAY].items()}, dialogs.base)
    for painter in items.values():
        bind(popups.RECORD_POPUP, painter, "record.rs:")

    @cache
    def recorded(caller, leave=frozenset()):
        """Record one popup. `leave` names the option painters that this list never has."""
        def outgoing(n):
            if n == popups.RECORD_POPUP:
                return direct[n] | {items[caller]}
            return (direct[n] | handlers[n]) - leave
        return continuations(popups.RECORD_POPUP, outgoing, terminal, size, set())[None]

    # The callback that copies one strip for a visitor of frozen rows. A popup layer has its own.
    adapter = one("PresentationSource::deliver(", "::_FUN(void*, unsigned char*, int, int)") if native else popups.LEND_PAINT
    if rust_lists:
        # Both the popup and live chapter refresh use the list's geometry
        # path. A shorter direct child of feed is insufficient evidence.
        to(list_frame.FEED, "<xp_core::glyph::Surface>::shade", "<xp_ffi::app::scene::list::layers::Frame<",
           "xp_ffi::app::scene::list::layered::replay_plan", "xp_ui_plan_replay", "xp_ui::draw::replay_geometry",
           "xp_ui::draw::geometry_impl::<true>", "xp_ui::draw::band::<true>", "xp_ui::draw::fill::<true>",
           "xp_ui::draw::native_span")
        rows_again = descend(list_frame.FEED)
        list_uploads[list_frame.SUBMIT, popups.FAST] = (
            (popups.FAST, *refresh, *display, *rows_again[0]), rows_again[1])
        list_uploads[list_frame.RECORD, popups.RECORD_POPUP] = recorded(list_frame.RECORD)

    def resident_paint(visitor):
        return one(visitor.split("::{lambda")[0], "::_FUN(void*, XpGlyphTarget const&, unsigned char)")

    @cache
    def behind(slot, visitor, repeat=False, ready=False, rows=None, late=False):
        if slot is None:
            group, root = "Popup", visitor
        else:
            group = slot.split(".")[0]
            root = next(values[slot] for values in (*slots.values(), chapters) if slot in values)

        recorder = group
        arm = None
        if group == viewer_page.GROUP:
            arm, rows = rows, None
            require(arm in viewer_page.ARMS, "Follow one base of the viewer at a time")
            recorder = arm if arm == viewer_page.ERROR else viewer.UNDERLAY
        labelled = group in reader.GROUPS or arm in (viewer_page.IMAGE, viewer_page.ERROR)

        def outgoing(n):
            if root in kept_routes.RUST:
                known = kept_routes.recording(root, n, direct[n])
                if known is not None:
                    return known | joined_edges[group][n]
            if group in list_frame.SCREENS and group != kept_routes.LISTS and (visitor or late):
                if n == root and root not in list_frame.GUARDS:
                    return list_frame.once(root, direct[n], direct)
                known = list_frame.guarded(n, root, direct) if root in list_frame.GUARDS else None
                if known is not None:
                    return known
            if group in list_frame.SCREENS or group in list_frame.COPIES:
                known = list_frame.outgoing(n, direct[n] | handlers[n], joined_edges[group], visitor)
                if known is not None:
                    return known
            if group == kept_routes.LISTS:
                known = reader_lists.outgoing(n, rows, slot in kept_slots)
                if known is not None:
                    return known
            if n == adapter and group == "Popup":
                return set()  # End this prefix at the callback, extend through popups.PAINT below.
            if n == root and group == "Sleep" and slot in slots[REPLAY] and not visitor:
                return set()  # sleep_device/rows.rs:116-119 rejects detached capture.
            if page and (labelled or group == "Lookup") and visitor and n == feed and page.shows_popup(visitor):
                return {page.feed}  # The label update installs its own feed, not a resident image.
            if n == feed and visitor in shown_visits:
                return {SHOWN_FEED}
            if n in clean and visitor in shown_visits:
                return {clean[n]}
            if n in resident_edges:
                return {resident_edges[n]}
            if joined and group in toolbar.GROUPS:
                known = bars.outgoing(n, visitor)
                if known is not None:
                    return known
            if page and ready and n in page.prepares | dictionary.PREPARES:
                return set()  # The first capture still holds its strip.
            if page and group in dictionary.GROUPS:
                children = direct[n] | handlers[n]
                if n in rasters and visitor:
                    children |= {resident_paint(visitor)}
                return shown.outgoing(n, children, group, visitor, root, sites.get(n, ()))
            if not native and n == prepare:
                return arms.get(recorder, direct[n])
            if group == xtc_page.GROUP and n == "xp_ui_plan_scene":
                return page.xtc.plan  # The error page records its one label itself.
            if n == "xp_ui_plan_scene":
                # A replay recorder does not install the EPUB status painter.
                if group == "Splash" and not native:
                    return {splash_text.RECORD}
                return {record} | joined_edges[recorder][n]
            if n == record and not composed:
                return {freeze[recorder]} if recorder in freeze else set(freeze.values())

            if native and group == "Message" and n.startswith("freezeListLeaf("):
                return {one("ListBandPresentation::text(")}  # SimpleScreenPresentation.cpp:491-495.
            children = direct[n] | handlers[n] | joined_edges[recorder][n]
            if recorder == viewer.UNDERLAY:
                children -= viewer_unused.get(n, set())
            if composed and group == "ViewerWhite":
                # rows.rs::white has popup=None and paints white, even if the
                # synchronous visitor is also used for composed viewer rows.
                children.discard(popup_action)
            if composed and root == SHOWN_FEED and n == paint:
                # shown.rs::Frame::prepare painted the first strip before
                # installing this feed. Visit::restore took its deferred bit.
                children.discard(page.native.restore)
            if arm:
                children = viewer_page.outgoing(n, children, arm, page.native, page.visit if visitor else None, viewer_bridge)
                if n in rasters and visitor:
                    children |= {resident_paint(visitor)}
            if page and labelled and slot != "EpubPage." + PAINT:
                return page.outgoing(n, children, visitor, root, sites.get(n, ()), arm)
            # Release 3 BootSplashPresentation.cpp:54-66 constructs a fresh
            # frame without replay(receipt). With no original it cannot
            # restore popups (ListBandPresentation.h:150,221 and .cpp:401).
            if native and group == "Splash" and n == list_delivery:
                children.discard("ListBandPresentation::restorePopups()")
            if native and n == root and group == "Message" and not repeat:
                children.discard(capture_list)
            list_visitor = group != "Qr" and not (native and group == "Splash")
            if n == list_delivery and visitor and list_visitor:
                # A live visit defers restore until the visitor asks for pixels.
                children.discard(page.native.restore if composed else "ListBandPresentation::restorePopups()")
                children.discard(page.native.detach if composed else one("ListBandPresentation::releaseDetachedRows("))
            # Only native list rows supply the popup action. The Rust rows
            # and PresentationSource::deliver both publish null in that slot.
            if group in ("Qr", "Splash", "Sleep", "Popup", *toolbar.GROUPS):
                children.discard(popup_action)
            if n in rasters and visitor:
                children.add(resident_paint(visitor))
            if visitor and ((n == list_delivery and list_visitor) or n == rows_delivery or any(
                    funcs[0].startswith((app + "scene::list::deliver", app + "sleep_device::rows::replay::"))
                    for _, funcs, _ in traces[n])):
                children.add(visitor)
            # A new Rust owner can also call the visitor directly.
            if slot and not native and visitor and n == root and group not in arms and group not in list_frame.SCREENS:
                if traces[n]:
                    children.add(visitor)
            for site in sites.get(n, ()):
                kind = site["kind"]
                if group in toolbar.GROUPS:
                    children.update(bars.rows(n, kind))
                    continue
                if kind == PAINT and group in list_frame.SCREENS:
                    children.add(list_frame.PAINT)
                elif composed and kind == PAINT and group == "ViewerWhite":
                    children.add(slots[PAINT]["ViewerWhite.PresentationRows.paint"])
                elif kind == PAINT and group in LIST_DELIVERY:
                    children.add(paint)
                elif kind == PAINT and (group in ("Qr", "Popup") or native and group == "Splash"):
                    children.add(adapter)
                elif kind == PAINT and group in ("Splash", "Sleep"):
                    owner = "Detached." if group == "Splash" else "Sleep."
                    children.update(name for key, name in slots[PAINT].items() if key.startswith(owner))
                elif joined and n == frozen_band:
                    continue  # No keyboard underlay.
                elif joined and kind == "release" and (n == "xp_native_splash_adopt" or
                                                       n.startswith("ListBandPresentation::releaseDetachedRows(")):
                    # Only fresh outputs are adopted by the three capture
                    # sites (sleep, popup snapshot and serial screenshot).
                    continue
                elif kind in OPTIONAL and n.startswith(anon + "SleepList::"):
                    # captureSleepList uses the null underlay default for all
                    # stored list owners (SleepListSource.h and .cpp:133).
                    continue
                elif kind != REPLAY:
                    targets_here = set(site["targets"])
                    if kind == PAINT:
                        # Only the toolbar receipt lends these (epub/toolbar_bands/{direct,pending}.rs).
                        targets_here -= {toolbar.PAINT, toolbar.PENDING_PAINT}
                    if joined and group in LIST_DELIVERY | {"Splash"}:
                        # Fresh list frames and the inner frozen copy never
                        # install a repeatable detached underlay.
                        targets_here -= set(list_frame.COPY.values())
                        if page:
                            # Only the percent dialog lends page rows below its own
                            # frame, and only of an EPUB page. dialog_routes.py follows them.
                            targets_here -= page.detached | dictionary.DETACHED
                    children.update(targets_here)
            return children

        nested = {}
        lone = group in list_frame.COPIES and group not in list_frame.BELOW
        if lone:
            pass  # Only a copy with rows below it reaches the tables of another owner.
        if page and group in dictionary.GROUPS:
            nested = dict(dictionary_endings)
        if page and not lone and group not in ("DictionaryPage", *toolbar.GROUPS):
            # Each table has its own page below, whatever the visiting owner is.
            tables = ["DictionaryPage"] + ["OptionPage"] * (group != "OptionPage")
            # A dialog finds the pixels of the page that rows() just prepared.
            held = ready or group in ("Dictionary", "Lookup")
            nested.update({slots[kind][f"{name}.DetachedRows.{kind}"]:
                           behind(f"{name}.DetachedRows.{kind}", None, True, held)
                           for name in tables for kind in dictionary.OPERATIONS})
            if labelled:
                nested[dictionary.PAINT] = behind("Dictionary." + PAINT, None)
        if page and not lone and not labelled and group not in dictionary.GROUPS + toolbar.GROUPS:
            # The label table has its own page below. Its reset() must
            # not see the recipes of the visiting owner.
            nested.update({name: behind("ReaderActionRepeat.DetachedRows." + kind, None, True, ready)
                           for kind, name in reader.OPERATIONS.items()})
            nested.update({name: behind(f"{xtc_page.GROUP}.DetachedRows.{kind}", None, True, ready)
                           for kind, name in xtc_page.OPERATIONS.items()})
            nested.update({name: behind(f"{toolbar.REPEAT}.DetachedRows.{kind}", None, True, ready)
                           for kind, name in toolbar.OPERATIONS.items()})
        if joined and slot in kept_slots:
            nested.update(kept_ends)
        tails = splash_edges if root == "xp_splash_replay" else {}
        if joined and group in toolbar.GROUPS:
            nested, tails = bars.below_receipt(behind, root)
        if rust_lists:
            if group in list_frame.BELOW:
                # The rows of the parent can be rebuilt, as below a native dialog.
                nested.update(dialogs.parents(behind, group in list_frame.COPIES))
            stored, own = copies.endings(behind, group, root, size)
            nested, tails = list_frame.Lazy({**nested, **stored}), {**tails, **own}
            if group in list_frame.PLAIN:
                tails[list_frame.RECORD, popups.RECORD_POPUP] = recorded(
                    list_frame.RECORD, frozenset((popups.DIALOG,)))
        # The page level draws messages and progress over the end page, never options.
        # A kept list holds a copy of its options (layers.rs: Receipt::keep). The same
        # painter draws it, so it is charged like the options of a live list.
        leave = frozenset((popups.DIALOG,)) if rows == "end" else frozenset()
        above = {(frame_capture, popups.RECORD_POPUP): recorded(frame_capture, leave)}
        above = {**above, **list_uploads}
        if kept_routes.RECORDED.get(root, (None, None))[1]:
            # A list with options on it is not kept (scene/list/memo.rs: keep). A reader list keeps a copy of them.
            above[list_frame.RECORD, popups.RECORD_POPUP] = recorded(list_frame.RECORD, frozenset((popups.DIALOG,)))
        return continuations(root, outgoing, lambda n: None if n in resident_edges else terminal(n),
                             size, symbols if slot else {adapter}, feed, file_edges | above | tails, nested)

    # displayedSource() can point to an owned popup. presentationSource()
    # already unwraps it (GfxRenderer.h:257-264).
    overlay = {n: (owned, popup, capture) for n in replay
               if n.startswith(("xp_native_sleep_capture", "ScreenshotUtil::", "SerialScreenshotState ",
                                "rustEpubResources("))}
    require(popup in frames and capture in direct[popup], "Changed rows of a popup layer")

    if joined:
        # The live popup visitor runs after capture returns. The
        # layer lends its rows with its own callback, which reads the band of the parent.
        for caller in sorted(live & overlay.keys()):
            visitor = visitors[caller]
            bind(popup, visitor, "overlay.rs:")
            tail, extra = behind(None, visitor)[adapter]
            require(not extra and underlay in direct[popups.LEND_PAINT], "Unexpected terminal charge at popup adapter")
            for task, path in paths[caller]:
                paths.setdefault(underlay, []).append((task, (*path, owned, popup, *tail, underlay)))

    if joined:
        given, extra = behind(toolbar.PENDING + "." + toolbar.RELEASED, None)[None]
        require(size(settle + given) + extra <= size(redraw), "Charge the toolbar release")
        # A visit of the pending rows can itself settle the baseline (pending.rs: borrow).
        installed = ("freeink::FreeInkDisplay::setResidentTextSource(", sync)
        if not release:
            installed = ("ResidentImageFrame::installPrepared(", "HalDisplay::setResidentTextSource(", *installed)
        require(any(v.startswith(anon + "physicalRenderOperation(") for v in visitors.values()),
                "Missing pending toolbar visitor")
        for caller, visitor in sorted(visitors.items()):
            installs = visitor.startswith(anon + "physicalRenderOperation(")
            if not installs and finish not in reachable(direct, {visitor}):
                continue
            visit_finish = to(visitor, finish, *installed) if installs else to(visitor, finish)
            for root in toolbar.ROOTS:
                for task, path in sorted(set(paths[caller])):
                    if not owners.exclusion(path, "visit", root):
                        paths[finish].append((task, (*path, root, *visit_finish)))

    if joined:
        chapters.update(dialogs.entries())
        entries = picker.entries()
        chapters.update({xtc.GROUP + "." + name: n for name, n in entries.items()})
        found = prefixes(rows, callers, set(entries.values()))
        # The refresh reads the installed list while present() is live.
        live_rows, unlisted = descend(list_frame.FEED)
        require(not unlisted, "Charge the end of the live chapter rows")
        feed_path = (*to(entries["render"], picker.refresh), *refresh, *display, *live_rows)
        chapter_routes = xtc.routes(found, entries, behind, size, feed_path)
        chapter_report = dict(elf=data["elf"], routes=chapter_routes)
        used_names = {n for r in chapter_routes for n in r["chain"]}
        chapter_report["frames"] = {n: frames[n] for n in sorted(used_names)}
        (out / "xtc-chapters.json").write_text(json.dumps(chapter_report, sort_keys=True) + "\n")

    def measured(exclude=None):
        return measure(paths, sites, slots, visitors, overlay, behind, size, exclude, list_refreshers)

    dialog_rows = ()
    if joined:
        # The layer records its labels after the rows below have been copied.
        own = lambda name: continuations(name, lambda n: direct[n] | handlers[n], terminal, size, set())[None]
        layer_tails = {popups.LABELS: ("label", recorded(popups.LABELS)), popups.SHOW: ("text copy", own(popups.BEGIN)),
                       popups.SUBMIT: ("refusal log", own(popups.LOG))}
        layer_rows = [dict(task=task, prefix=path, pc=None, kind=kind, tail=tail, extra=extra, total=size(path + tail) + extra)
                      for caller, (kind, (tail, extra)) in layer_tails.items()
                      for task, path in sorted(set(paths[caller]))]
        require({kind for kind, _ in layer_tails.values()} == {row["kind"] for row in layer_rows},
                "Missing prefix of the popup layer")
        dialog_rows = list(dialogs.painting(prefixes(rows, callers, {dialog_routes.CAPTURE})[dialog_routes.CAPTURE], behind, size))
        # The other kind of owned presentation: a list kept while the next screen opens.
        kept_ports = {kind: names - set(receipts["popup"].values()) for kind, names in kept_ports.items()}
        kept_ends.update(kept_routes.chunks(direct, descend, size))
        kept_ends.update(kept_routes.card(direct, physical["roots"], frames))
        kept_routes.check_options()
        kept_lists, receipts["KeptList"] = kept_routes.owners(functions, (work / "firmware.elf").read_bytes(), kept_ports, nm)
        for name, group in kept_lists.items():
            deliver, strip, where = kept_routes.DELIVERY[name]
            bind(owned, name, "PresentationSource.h:")
            lending = kept_routes.lending(name)
            require(deliver in direct[lending[-1]] and strip in frames, f"Changed delivery of {name}")
            if name in kept_routes.RECORDED:
                closure, rebuild = kept_routes.RECORDED[name]
                require(kept_routes.LEND in direct[name], f"Changed rebuild of {name}")
                callback(kept_routes.LEND, closure, "scene/kept_list.rs:")
                if rebuild:
                    if outlined := kept_routes.outlined(closure, direct, blocks, frames):
                        handlers[closure].add(bind(outlined, rebuild, ""))
                    else:
                        callback(closure, rebuild, "scene/list/memo.rs:")
            for visitor in visitors.values():
                bind(deliver, visitor, where)
            chapters[group + ".kept.rebuild"] = name
            kept_slots.add(group + ".kept.rebuild")

        def kept_delivery(visitor):
            """The visitor runs after the rebuild has returned, and reads the frozen rows."""
            below = behind(None, visitor)
            for name, (deliver, paint, _) in sorted(kept_routes.DELIVERY.items()):
                lending = kept_routes.lending(name)
                yield (*lending, deliver, *below[None][0]), below[None][1]
                if adapter in below:
                    pixels, extra = behind(kept_routes.PIXELS, None, True)[None]
                    # Both callbacks copy one strip. Only their frames differ.
                    path = tuple(paint if n == adapter else n for n in below[adapter][0])
                    yield (*lending, deliver, *path, *pixels), extra

        def kept_rebuild(name, group):
            for kind in kept_routes.ReaderLists.ENTRY if group == kept_routes.LISTS else (None,):
                tail, extra = behind(group + ".kept.rebuild", None, False, False, kind)[None]
                yield kind or group, tail, extra

        kept_rows = list(kept_routes.measure(replay, paths, visitors, kept_lists, (owned,), kept_rebuild,
                                             kept_delivery, size))
    if rust_lists:
        list_frame.check_repeat()
        list_frame.check_plain(paths, direct, {slot.partition(".")[0]: name for slot, name in slots[REPLAY].items()},
                               owners.OPTION, owners.OPTION_SUBMITTERS, owners.exclusion)
    raw = measured()
    if native:
        report = raw
        report["native_refs"] = native_refs
    else:
        try:
            owners.check_sources()
            owners.check_message_callers(direct)
            owners.check_option_callers(direct)
        except (ConfigError, OSError) as error:
            # Keep diagnostic output and charge every combination on drift.
            print(f"Replay exclusions disabled: {error}", file=sys.stderr)
            report = dict(raw, exclusions_disabled=str(error))
        else:
            report = measured(owners.exclusion)
        raw["splash_text"] = report["splash_text"] = splash_proof
        raw["picture_decode"] = report["picture_decode"] = picture
    if joined:
        report["joined_refs"] = receipts
        dialog_routes.join(report, dialog_rows)
        dialog_routes.join(report, kept_rows, "kept list")
        dialog_routes.join(report, layer_rows, "popup layer")
    if in_memory:
        # The full run writes the evidence. This one only needs the totals.
        (out / "replay-resident.json").write_text(json.dumps(dict(elf=data["elf"], routes=report["routes"],
                                                                 tails=report["tails"], picture_decode=picture,
                                                                 matched=matched_totals(rows, report["routes"])), sort_keys=True) + "\n")
        return
    if data.get("gh_release"):
        report["splash_conditions"] = splash_text.release_bounds(report, paint_paths, size)
    maxima = report["maxima"]
    # Only rows::deliver lends this paint, and only white.rs calls deliver.
    # Its tables are private to the release profile, so no registered replay
    # reaches the slot. Measure it below without inventing a task prefix.
    private = {"xp_option_paint"} & symbols
    missing = symbols - {key.split("/")[1] for key in maxima} - set(slots.get(PLANE, {}).values()) - private
    require(not missing, f"Unreached rustslots {missing}")
    charged = {v for result in (raw, report) for tail in result["tails"] for v in tail["chain"]}
    idle = set(slots.get(USE, {}).values()) - charged
    require(not idle, f"Uncharged visitors {idle}")
    # Filtering can expose a different deepest nested callback. Include
    # its frames even if the unfiltered winner used a different tail.
    used = {v for row in raw["routes"] for v in row["prefix"]}
    used.update(v for route in controllers.values() for v in route["chain"])
    used.update(v for result in (raw, report) for tail in result["tails"] for v in tail["chain"])
    report.update(elf=data["elf"], slots=slots, sites=sites, bindings=proof, controllers=controllers,
                  restored=[[r["caller"], r["callee"]] for r in data["restored"]],
                  matched=matched_totals(rows, report["routes"]),
                  frames={n: frames[n] for n in sorted(used)})
    # display.rs:640-648,694-696. X3 never calls the plane slot. Keep the
    # linked continuation for inspection without inventing a task prefix.
    report["plane_only"] = {}
    for slot, name in slots.get(PLANE, {}).items():
        chain, extra = behind(slot, None)[name]
        report["plane_only"][name] = dict(chain=chain, total=size(chain) + extra)
    report["white_only"] = {}
    for name in sorted(private):
        def painted_by(n):
            return direct[n] | handlers[n] | {t for s in sites.get(n, ()) if s["mode"] == "option" for t in s["targets"]}
        chain, extra = continuations(name, painted_by, terminal, size, set())[None]
        report["white_only"][name] = dict(chain=chain, total=size(chain) + extra)
    if not native:
        comparison = dict(raw, elf=data["elf"], slots=slots, sites=sites,
                          restored=report["restored"], frames=report["frames"])
        (out / "replay-unfiltered.json").write_text(json.dumps(comparison, sort_keys=True) + "\n")
    name = "replay-native.json" if native else "replay-stack.json"
    (out / name).write_text(json.dumps(report, sort_keys=True) + "\n")


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description="Compare native release 3 replay using its own completed audit")
    parser.add_argument("--native-release3", required=True, type=Path, metavar="AUDIT_DIR")
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    args = parser.parse_args()
    qualify(args.native_release3, args.tool_prefix, native=True)
