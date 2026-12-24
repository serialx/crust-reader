"""Continue the X3 task routes through stored renderer callbacks."""

from collections import defaultdict
from functools import cache
import json
from pathlib import Path
import re
import subprocess
import sys

from graph_inventory import graph, reachable
from linked import ConfigError, _elf_words, aliases, digest, require
import dialog_routes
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
LIST_DELIVERY = {"Message", "TextSettings", "Crash", "RecordedList", "Menu", "Update", "Wifi", "Transfer", "Home", "ReaderList", viewer.UNDERLAY, viewer_page.GROUP, xtc.GROUP} | set(owners.KO)
LIMITS = {"loop": 8192, "render": 6656}
# Only a kept list lends rows with this copy, so no general site reaches it. kept_routes.py follows it.
KEPT = {"KeptList." + PAINT: kept_routes.LIST[1]}
# app/scene/shown.rs sends a shown screen again, with the border of a screenshot or without it.
SHOWN = "<xp_ffi::app::scene::shown::Frame>::"
SHOWN_FEED = "xp_screen_feed"
REDRAW_ROWS = "Screen." + USE
VISITS = {popups.ASK: "Popup." + USE, popups.VISIT: "PopupLoan." + USE}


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


def indirect_sites(blocks, elf, prefix):
    # Include register tails. A resolved AUIPC pair has an address annotation.
    pcs = {m[1]: n for n, body in blocks.items()
           for m in re.finditer(r"^([0-9a-f]+):\s+\w+\s+(?:jalr|jr)\s+\w+$", body, re.M)}
    output = subprocess.check_output([prefix + "addr2line", "-aifC", "-e", elf],
                                     input="".join(f"0x{pc}\n" for pc in pcs), text=True)
    traces = defaultdict(list)
    for pc, trace in re.findall(r"^0x(\w+)\n([\s\S]*?)(?=^0x|\Z)", output, re.M):
        lines = trace.strip().splitlines()
        traces[pcs[pc]].append((pc, lines[::2], lines[1::2]))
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
    if function == "xp_keyboard_band":
        return "band", "keyboard"
    if function.startswith("<xp_ffi::app::keyboard::replay::Pixels as ") and function.endswith(">::drop"):
        return "release", "keyboard"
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
                names = [] if mode in ("keyboard", "option") or (native and kind != REPLAY) else targets(slots, kind)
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
            # See network/wifi.rs:592-643,730 and wifi_owner/mod.rs:422,466.
            if "xp_ffi::plugin::drain::after_join" in path:
                if "wifi::EffectHost>::call" in n and "wifi::State>::apply::" not in parent:
                    continue
                if "wifi_owner::Wifi<" in n and n.endswith(">::run") and parent.endswith(("::enter", "::keyboard_returned")):
                    continue
            # Only Library rebuild passes -1 to the native restore arm.
            if (n == "xp_native_popup_band" and len(path) > 1 and path[1].startswith("restorePopupUnderlay(")
                    and "library_list::session::Screen>::rebuild" not in parent):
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
                # read clears popupsDeferred (ListBandPresentation.cpp: lendRows, prepare).
                # app/scene/shown.rs prepares its frame in the same way, and layers.rs: read
                # clears the mark of the Rust frame before it restores the popups.
                if uploaded and child in ("ListBandPresentation::restorePopups()", list_frame.RESTORE):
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
    require(all(n.startswith(("freeink::ui::GfxRendererTarget::triangle(", "rustAppResources(GfxRenderer&"))
                for n in callers_of_fill), f"Review polygon callers: {sorted(callers_of_fill)}")
    triangle, resources, renderer = sources
    require("renderer.fillPolygon(xs, ys, 3, " in triangle, "Changed triangle corners")
    require(re.search(r"if \(count > 5\) return;\s+int xs\[5\];\s+int ys\[5\];", resources)
            and resources.count("fillPolygon(") == 1
            and "target->fillPolygon(xs, ys, count, " in resources, "Changed polygon corners")
    require("for (int i = 0; i < numPoints; i++) {\n      if ((yPoints[i] < scanY" in renderer
            and renderer.count("nodeX[nodes++]") == 1
            and "std::sort(nodeX.get(), nodeX.get() + nodes);" in renderer, "Changed polygon rows")
    # 64 bytes are 16 int values. The first test leaves before either deep branch.
    guard = re.search(r"\sli\s+(\w+),64\n[^\n]*\ssub\s+(\w+),\w+,\w+\n[^\n]*\sbge\s+(\w+),(\w+),", blocks[loop])
    require(guard and guard[1] == guard[3] and guard[2] == guard[4]
            and not re.search(r"\sjalr?\s", blocks[loop][:guard.end()]), "Changed integer sort guard")
    direct[loop] = set()


def measure(paths, sites, slots, visitors, overlay, behind, after, size, exclude=None, shows=frozenset()):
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
                    later = {}
                    skipped = {}
                    # A one-time capture leaves the saved popups out. A sleep picture and
                    # the serial screenshot keep them inside the route of the list.
                    late = popups.captured_by(chain) == popups.SHOW or chain[-1] == popups.CAPTURE and site["mode"] == "visit"
                    for slot, root in slots[kind].items():
                        if exclude and (kind == REPLAY or slot.partition(".")[0]
                                        in reader.GROUPS + dictionary.GROUPS + toolbar.GROUPS
                                        or root in owners.KEYBOARD_SLOTS | owners.COVER_SLOTS):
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
                        if exclude and owners.pixels_ready(chain, root):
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
                        if kind == REPLAY:
                            # What the caller does with a list after its route has returned.
                            start, endings = after(slot, chain, late, {v[4] if len(v) > 4 else None for v in variants})
                            for tail, extra in endings:
                                total = size(start + tail) + extra
                                if root not in later or total > later[root]["total"]:
                                    index = tails.setdefault((tail, extra), len(tails))
                                    later[root] = dict(total=total, tail=index)
                    if skipped:
                        excluded.append(dict(task=task, prefix=chain, pc=site["pc"], reasons=skipped))
                        if len(skipped) == len(slots[kind]):
                            continue
                    require(alternatives, f"No replay continuation for {n}")
                    for start, found, step in ((chain, alternatives, None), (popups.keeper(chain), later, "after")):
                        if not found:
                            continue
                        for target, variant in found.items():
                            key = task + "/" + target
                            if key not in maxima or variant["total"] > maxima[key]["total"]:
                                maxima[key] = dict(**variant, task=task, prefix=start, pc=site["pc"])
                        results.append(dict(task=task, prefix=start, pc=site["pc"], dispatch_depth=min(len(path), len(start)),
                                            targets=found, total=max(v["total"] for v in found.values()),
                                            **({"step": step} if step else {})))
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
            if anchor not in table or r["total"] > results[table[anchor]]["total"]:
                table[anchor] = i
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
            i = max(variants, key=lambda i: results[i]["total"])
            matched[label] = dict(before=row["total"], replay=i, total=max(row["total"], results[i]["total"]))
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
    connect(app + "driver::prepare", one(anon + "serviceConsole("), "driver.rs:266")
    connect(app + "take_screenshot", one(anon + "appRuntime()::{lambda(XpAppScreenshot", "*))"), "screenshot.rs:44")
    # GUI.drawPopup is virtual. The linked X3 image has one implementation
    # and two live native dispatchers (the plugin toast and the sleep join).
    theme = one("BaseTheme::drawPopup(")
    toast = owners.TOAST
    joining, = [n for n, calls in traces.items() if n.startswith("SleepNetwork::join(")
                and any("main.cpp:403" in l for _, _, loc in calls for l in loc)]
    connect("xp_plugin_drain_all", toast, "drain.rs:101")
    connect(toast, theme, "PluginEvents.cpp:550")
    connect(app + "driver::sleep_events", one("enterDeepSleep("), "driver.rs:89")
    connect("xp_sleep_network_join", joining, "sleep_network.rs:116")
    connect(joining, theme, "main.cpp:403")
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
                             "xp_shape_visual", "xp_ui_plan_text", "<xp_ffi::app::text_fit::Fit>::",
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
        if walk and n == "xp_native_shape":
            # Its caller xp_shape_visual can be inlined. No recorded route names the shaper.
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

    def to(a, b):
        def walk(n, path):
            if n == b:
                yield path
                return
            for child in sorted(direct[n] - set(path)):
                if child in ancestors:
                    yield from walk(child, (*path, child))
        ancestors = reachable(reverse, [b])
        return max(walk(a, (a,)), key=size)
    return to


def home_services(functions, work):
    # abi.rs:608-649 and RustAppResources.cpp:249-264,363-371. Inspect the
    # actual X3 table since bitmap info and close have identical arguments.
    root = "rustAppResources(GfxRenderer&, MappedInputManager&)::"
    addresses = [int(line.split()[0], 16) for line in (work / "symbols.txt").read_text().splitlines()
                 if line.endswith(" " + root + "resources")]
    require(len(addresses) == 1, "Missing Home resources table")
    words = _elf_words((work / "firmware.elf").read_bytes(), addresses[0], 21)
    require(words, "Unreadable Home resources table")
    result = {}
    for field, index, signature, ordinal in (
        ("thumbnail_path", 13, "XpAppText, long, unsigned char (*)(void*, XpAppText), void*", 1),
        ("bitmap_open", 14, "XpAppText", 3),
        ("bitmap_info", 15, "void*", 1),
        ("bitmap_close", 16, "void*", 2),
        ("icon_draw", 20, "unsigned char, XpUiRect", 1),
    ):
        target = root + f"{{lambda({signature})#{ordinal}}}::_FUN({signature})"
        require(target in functions and int(functions[target]["address"], 16) == words[index],
                f"Changed Home service {field}")
        result[field] = target
    return result


def home_icon_site(block, sites):
    # bands/sleep.rs:96 inlines without a line number in the X3 ELF.
    # The resource pointer loads word 20. Only the icon byte load can
    # intervene between the target load and the register call. objdump can
    # append an address that it guessed from an earlier lui.
    pattern = (r"\blw\s+(\w+),80\(\w+\)(?:\s+# [^\n]*)?\n"
               r"(?:\w+:\s+\w+\s+lbu\s+a0,4\(\w+\)\n)?"
               r"(\w+):\s+\w+\s+jalr\s+\1$")
    pcs = [pc for _, pc in re.findall(pattern, block, re.M)]
    require(len(pcs) == 1 and pcs[0] in {pc for pc, _, _ in sites}, "Missing Home icon draw")
    return pcs


def home_kind_site(block, elf):
    # The other register jump in the recorder is the local five-way Kind
    # match (bands/sleep.rs:7-13). Verify all destinations in this function.
    matches = re.findall(r"\blbu\s+a1,8\(a1\)\n.*slli\s+a1,a1,0x2\n.*\n"
                         r".*addi\s+a2,a2,.* # (\w+) <.*\n.*add\s+a1,a1,a2\n.*\n"
                         r".*lw\s+a1,0\(a1\)\n.*\n.*\n(\w+):\s+\w+\s+jr\s+a1$", block, re.M)
    require(len(matches) == 1, "Missing Home art switch")
    address, pc = matches[0]
    words = _elf_words(elf, int(address, 16), 5)
    require(words and all(f"\n{word:x}:" in block for word in words), "Nonlocal Home art switch")
    return pc


def adoption_table(body, name):
    """Addresses of the table passed in a2. The caller checks the words stored there.
    objdump gives no name when the table starts a 4 KiB page: lui, then mv a2,a2.
    """
    refs = re.findall(rf"addi\s+a2,.*?# (\w+) <{re.escape(name)}>", body)
    return refs or [page + "000" for page in re.findall(r"lui\s+a2,0x(\w+)\n[^\n]*\smv\s+a2,a2(?=\n|$)", body)]


def joined_bindings(functions, blocks, elf):
    """Require the actual receipt writers, including the four-word keyboard dispatch prefix."""
    writers = {
        "xp_recorded_list_replay": "<xp_ffi::app::settings::painted::Frame>::prepare",
        "xp_transfer_replay": "xp_ffi::app::transfer::paint::prepare",
        "xp_home_replay": "<xp_ffi::app::home::Home>::paint_frame",
        "xp_menu_replay": "xp_ffi::app::startup::replay::menu::record",
        "xp_update_replay": "xp_ffi::app::updates::paint::replay::prepare",
        "xp_keyboard_replay": "<xp_ffi::app::keyboard::NativeHost as xp_ui::keyboard::owner::Host>::paint::<",
        "xp_keyboard_paint": "xp_keyboard_replay",
        "xp_wifi_replay": "xp_wifi_capture_text",
        owners.CHAPTERS: xtc.OWNER + "present",
        "xp_details_replay": "<xp_ffi::app::catalog::details::page::Page as xp_ffi::app::catalog::details::View>::render",
    }
    writers["xp_reader_list_replay"] = "<xp_ffi::app::epub::children::owned::ListFrame>::paint"
    writers.update({name: caller for caller, name in owners.KO_OPTIONS.items()})
    writers[owners.KO["ManualSync"]] = "<xp_ffi::app::epub::manual_sync::ManualSync>::draw"
    for group, ty in owners.SHELLS.items():
        writers[owners.KO[group]] = f"<xp_ffi::app::catalog::shell::Shell<{ty}> as xp_ffi::app::Session>::render"
    writers[owners.DIALOG] = dialog_routes.WRITERS[0]
    evidence = {}
    for symbol, writer in writers.items():
        ref = f'# {functions[symbol]["address"]} <{symbol}>'
        refs = [line for n, body in blocks.items() if n.startswith(writer)
                for line in body.splitlines() if ref in line and "addi" in line]
        require(refs, f"Missing linked receipt {writer} -> {symbol}")
        evidence[symbol] = refs
    # The end page and percent popup build their own resources (end.rs, menu_underlay.rs).
    ref = f'# {functions["xp_reader_list_replay"]["address"]} <xp_reader_list_replay>'
    stored = {n for n, body in blocks.items() if ref in body}
    writers = [one for one in owners.READER_WRITERS if not any(n.startswith(one) for n in stored)]
    require(not writers and all(n.startswith(owners.READER_WRITERS) for n in stored),
            f"Review reader list receipt writers: {stored}")
    evidence["ReaderList.writers"] = sorted(stored)
    evidence["Dialog.writers"] = dialog_routes.writers(functions, blocks)
    refs = adoption_table(blocks["xp_keyboard_replay"], "xp_ffi::app::keyboard::replay::KEYBOARD")
    require(len(refs) == 1, "Missing keyboard adoption table")
    address = int(refs[0], 16)
    names = ["xp_keyboard_" + op for op in ("band", "release", "prepare", "release_pixels")]
    words = _elf_words(elf, address, 7)
    require(words and words[:6] == [int(functions[n]["address"], 16) for n in names] + [0, 0]
            and words[6] & 255 == 0, "Changed keyboard operations table")
    evidence["KEYBOARD"] = dict(address=refs[0], words=words)
    refs = adoption_table(blocks["xp_details_replay"], "xp_ffi::app::catalog::details::page::replay::cover::COVER")
    require(len(refs) == 1, "Missing Details adoption table")
    words = _elf_words(elf, int(refs[0], 16), 7)
    names = ["xp_details_" + op for op in ("band", "release", "prepare", "release_pixels")]
    require(words and words[:6] == [int(functions[n]["address"], 16) for n in names] + [0, 0]
            and words[6] & 255 == 0, "Changed Details operations table")
    evidence["COVER"] = dict(address=refs[0], words=words)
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
        "TextSettings": "textsettings::" + anon + "Replay::deliver",
    }
    slots = {}
    evidence = {}
    for group, name in names.items():
        symbol = name + "(void*, void (*)(void*, PresentationRows&), void*, DetachedRows*, bool)"
        require(symbol in functions, f"Missing native replay {symbol}")
        ref = f'# {functions[symbol]["address"]} <{symbol}>'
        refs = [(n, line) for n, body in blocks.items() if ref in body
                for line in body.splitlines() if ref in line and "addi" in line]
        initializer = {"Crash": anon + "prepareStartupBands(", "Splash": anon + "prepareStartupBands(",
                       "TextSettings": "textsettings::present("}.get(group, "xp_native_simple_band_prepare")
        refs = [(n, line) for n, line in refs if n.startswith(initializer)]
        require(refs, f"No linked receipt for {group}")
        evidence[group] = refs
        slots[group + "." + REPLAY] = symbol
    return {REPLAY: slots}, evidence


def qualify(out, prefix, native=False, in_memory=False):
    """Measure every stored replay. An in-memory run leaves out font files and Indic shaping."""
    work = out / "stack/candidate/default"
    data = json.loads((out / "simple-screen-stack.json").read_bytes())
    physical = json.loads((out / "sleep/RESULT.json").read_bytes())
    require(data["elf"] == physical["elf_sha256"], "Mixed replay images")
    require(digest(work / "firmware.elf") == data["elf"], "Stale replay ELF")
    rows = data["routes"]
    functions, direct, _, blocks = graph(work)
    frames = {n: r["frame"] for n, r in functions.items()}
    polygon_sort(blocks, direct, [(ROOT / path).read_text() for path in POLYGON_SOURCES])
    native_refs = {}
    if native:
        slots, native_refs = native_bindings(functions, blocks)
    else:
        slots = bindings(POLICY.read_text().splitlines(), frames)
        receipts = {"popup": popups.split_slots(slots)}
        receipts["popup steps"] = popups.bind_steps(functions, direct, blocks)
        popups.check_takes()
        # OwnedPresentation::visit dispatches these through their own table.
        kept_ports = {kind: set(slots.pop(kind, {}).values()) for kind in (kept_routes.PORT, kept_routes.RELEASE)}
    rust_lists = frozenset() if native else list_frame.register(slots, frames, direct)
    page = "xp_epub_page_replay" in frames and not native
    if page:
        reader.check_sources()
        xtc_page.check_sources()
        reader.check_slots(slots)
        dictionary.check_sources()
        dictionary.check_slots(slots)
        toolbar.check_sources()
        toolbar.check_slots(slots)
        viewer_page.check_slots(slots)
    # A stored visitor is an argument of its caller's replay, not an owner to
    # dispatch. Its frames count inside the owner's chain, checked below.
    symbols = {name for kind, group in slots.items() if kind != USE for name in group.values()}
    joined = not native and bool(set(owners.JOINED.values()) & frames.keys())
    if joined:
        owners.check_joined_slots(slots)
        owners.check_sources()
        owners.check_joined_sources()
        receipts |= joined_bindings(functions, blocks, (work / "firmware.elf").read_bytes())
        if rust_lists:
            receipts[list_frame.OWNER] = list_frame.check_table(functions, blocks, (work / "firmware.elf").read_bytes())
    traces = indirect_sites(blocks, work / "firmware.elf", prefix)
    list_refreshers = list_frame.refreshers(rust_lists, direct, traces)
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
        data["restored"] += xtc.released(image, one)
        data["restored"] += dialog_routes.released(image, one)
    restored = {(r["caller"], r["callee"]) for r in data["restored"]}
    size = costs(frames, restored)

    def bind(caller, target, source):
        pcs = [pc for pc, _, loc in traces[caller] if any(source in l for l in loc)]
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
                             traces, services, work)
        receipts["EpubPage"] = page.evidence
        shown = dictionary.Dictionary(functions, blocks, (work / "firmware.elf").read_bytes(), one, bind, traces,
                                      page, work)
        receipts["DictionaryPage"] = shown.evidence
        receipts["Toolbar"] = toolbar.evidence(functions, blocks, (work / "firmware.elf").read_bytes())
    if joined:
        # SimpleScreenPresentation.cpp:668-674 takes the native Frozen
        # operations, never the outer keyboard recipe or Rust list table.
        # The keyboard builds a new frame without useDetachedUnderlay.
        frozen_band = one("ListBandPresentation::Frozen::band(")
        frozen_release = one("ListBandPresentation::releaseDetachedRows(", "#1}::_FUN(void*)")
        inner = {"band": frozen_band, "release": frozen_release}
        for caller, group in sites.items():
            for site in group:
                if site["mode"] == "keyboard":
                    site["targets"] = [bind(caller, inner[site["kind"]], "replay.rs:")]
                elif site["mode"] == "option":
                    # white.rs passes only its own two tables to rows::deliver.
                    site["targets"] = [bind(caller, app + "epub::option_popup::white::band", "option_popup/rows.rs:")]
        owners.check_joined_sites(sites)
    callers = task_callers(direct, traces, one, bind)
    replay = find(REPLAY)
    # Guard against a stripped or newly unrecognised inlined site. The
    # actual set can grow without changing this floor or the target set.
    for start in ("xp_native_sleep_capture", "SerialScreenshotState writeSerialScreenshot",
                  "rustEpubResources(", "ScreenshotUtil::withSource(", popups.ASK, popups.VISIT, popups.CAPTURE):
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
            require(visitors[n] == {popups.ASK: popups.POPUP_VISIT, popups.VISIT: popups.LOAN_VISIT}[n],
                    f"Changed visitor of {n}")
            ref = f'# {functions[visitors[n]]["address"]} <{visitors[n]}>'
            require(ref in blocks[n], f"Missing visitor argument in {n}")
            continue
        start = anon + "physicalRenderOperation(" if n.startswith("rustEpubResources(") else n.split("::{lambda")[0]
        visitor = one(start, "::_FUN(void*, PresentationRows&)")
        require("<" + visitor + ">" in blocks[n], f"Missing visitor initializer in {n}")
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
    require(popups.ABOVE in direct[option] and popups.ASK in direct[popups.ABOVE], "Changed option submission")
    ask = (option, popups.ABOVE, popups.ASK)
    text_path = ("vPortTaskWrapper", "ActivityManager::renderTaskTrampoline(void*)",
                 "ActivityManager::renderTaskLoop()", "xp_app_render", owners.TEXT, owners.TEXT_POPUP)
    require(any(task_chain(r)[:4] == text_path[:4] for r in rows.values()), "Missing render task prefix")
    for a, b in zip(text_path[2:], text_path[3:]):
        require(b in direct[a], f"Missing Text Settings option edge {a} -> {b}")
    require(option in direct[owners.TEXT_POPUP], "Missing Text Settings option submission")
    paths[popups.ASK].append(("render", (*text_path, *ask)))

    if joined:
        # settings/section.rs:303-305 reuses the text popup submission
        # but lends a different receipt (section/paint.rs:26-49).
        section = one("<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::render")
        section_path = (*text_path[:4], section, owners.SECTION, owners.TEXT_POPUP)
        for a, b in zip(section_path[3:], section_path[4:]):
            require(b in callers[a], f"Missing Settings option edge {a} -> {b}")
        paths[popups.ASK].append(("render", (*section_path, *ask)))
        for caller in owners.KO_OPTIONS:
            path = (*text_path[:4], caller, owners.TEXT_POPUP)
            for a, b in zip(path[3:], path[4:]):
                require(b in callers[a], f"Missing KO option edge {a} -> {b}")
            paths[popups.ASK].append(("render", (*path, *ask)))

    # Join the checked display HAL chain at refresh. The gray base can also fall
    # back to displayBuffer. Retain both X3 controllers and all caller frames.
    upload = "xp_display_execute_source"
    refresh = next(r["chain"] for r in rows.values() if upload in r["chain"])
    start = next(i for i, n in enumerate(refresh) if n.startswith("rustAppResources("))
    refresh = refresh[start:refresh.index(upload)+1]
    to = longest_direct(direct, size)
    display = to(upload, feed)[1:]
    if not native:
        bind(present, refresh[0], "list.rs:317" if joined else "list.rs:378")
        bind(transfer, refresh[0], "sleep_device.rs:222")
        for refresher in list_refreshers:
            bind(refresher, refresh[0], "")  # The call of show() has no line of its own.
        if page:
            bind(xtc_page.SHOW, refresh[0], "list.rs:317")
            bind(xtc_page.UPLOAD, refresh[0], "xtc/page.rs:84")
        dispatch = refresh[refresh.index("xp_hal_display_refresh")+1]
        gray = "xp_native_sleep_gray_base"
        gray_base = one("freeink::FreeInkDisplay::displayGrayscaleBase(freeink::GrayscaleMode")
        buffer = one("freeink::FreeInkDisplay::displayBuffer(")
        require(gray_base in direct[dispatch] and buffer in direct[gray_base], "Changed gray base fallback")
        gray_refresh = [*to(gray, "xp_hal_display_refresh")[1:], dispatch, gray_base, *refresh[refresh.index(buffer):]]
        gray_driver = one("freeink::RustPanelDriver::beginGrayscale(")
        bind(gray_base, gray_driver, "FreeInkDisplay.cpp:")
        require(refresh[-2] in direct[gray_driver], "Changed grayscale driver")
        gray_direct = [*gray_refresh[:gray_refresh.index(gray_base)+1], gray_driver, *refresh[-2:]]
        if page:
            # The dialog over a dictionary page uses the same application refresh.
            shows = dictionary.PRESENT
            bind(shows, refresh[0], "publication_physical.rs:63")
            for task, path in prefixes(rows, callers, {shows}, immediate)[shows]:
                paths.setdefault(feed, []).append((task, (*path, *refresh, *display)))
        for n in sorted(sources):
            # page.rs base() and the gray pass use the same renderer services.
            tail = max((gray_refresh, gray_direct), key=size) if n == gray else refresh
            if page and n == xtc_page.UPLOAD:
                tail = max((refresh, gray_refresh[1:], gray_direct[1:]), key=size)
            for task, path in paths[n]:
                # startup.rs:78-94,120-133. Only synchronous splash entry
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
            for n in drawing:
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
            settle = to(operation, finish)
            hal = "xp_hal_display_refresh"
            redraw = (*to(operation, hal), *refresh[refresh.index(hal) + 1:], *display)
            paths[finish] = above[finish] + [(task, path + settle) for n in drawing for task, path in above[n]]
            for task, path in paths[finish]:
                paths[feed].append((task, (*path, *to(driver, upload), *display)))
            # A new toolbar installs its feed, then the reader asks for the refresh.
            ask = to(toolbar.SESSION + "prepare_toolbar", toolbar.SESSION + "render_operation")[1:]
            for task, path in above[toolbar.SESSION + "prepare_toolbar"]:
                paths[feed].append((task, (*path, *ask, *redraw)))

        # The popup can read the captured parent again during upload. The
        # capture and preparation frames have returned by the time it does so.
        list_feed = one("ListBandPresentation::feed(")
        paint_rows = one("ListBandPresentation::paintRows(")
        native_refresh = one(anon + "refreshPopup(")
        underlay = popups.PAINT
        for target in (popups.FAST, native_refresh):
            bind(popups.SEND, target, "overlay.rs:")
        bind(popups.FAST, refresh[0], "popup.rs:")
        bind(feed, list_feed, "display.rs:")
        bind(feed, popups.FEED, "display.rs:")
        require(refresh[1] in direct[native_refresh] and paint_rows in direct[list_feed]
                and underlay in direct[popups.FEED], "Popup upload changed")

        # The asker puts its own refresh function into the request.
        fast, slow = (popups.FAST, *refresh), (native_refresh, *refresh[1:])
        for task, path in paths[popups.SEND]:
            require(path[-2] == popups.SHOW, f"Review the sender of a popup: {path[-2]}")
            paths[underlay].append((task, (*path, *(fast if popups.DRAWN in path else slow), *display, popups.FEED, underlay)))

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
            "release": [to(operation["release"], reset)],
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
    list_delivery = one("ListBandPresentation::deliver(")
    rows_delivery = one("PresentationSource::deliver(")
    record = one("ListBandPresentation::recordList(", "unsigned char const*, unsigned int)")
    freeze = {
        "Crash": one(anon + "StartupLabels::freeze("),
        "TextSettings": one("textsettings::(anonymous namespace)::Capture::freeze("),
        "Qr": one(anon + "SleepList::freeze("),
    }
    prepare = "xp_native_simple_band_prepare"
    capture_list = one("captureSleepList(")
    bind("xp_ui_plan_scene", record, "ui_plan.rs:1575" if joined else "ui_plan.rs:1556")
    if native:
        end = "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)"
        freeze["Message"] = one(anon + "MessagePresentation::replay(", end)
        freeze["Splash"] = one("BootSplashPresentation::prepareRows(", end)
        arms = {}
        startup = None
    else:
        freeze["Message"] = one(anon + "deliverMessage(", "XpUiCommand const&, XpUiRect)")
        simple = one(anon + "SimpleDelivery::prepare(")
        startup = one(anon + "prepareStartupBands(")
        text = one("textsettings::present(")
        arms = {"Crash": {startup}, "Message": {simple, capture_list}, "Qr": {capture_list, rows_delivery},
                "TextSettings": {text}}
        if viewer.SLOT in slots[REPLAY]:
            # The base below a viewer popup is an image or the confirmation dialog.
            arms[viewer.UNDERLAY] = {one("viewer::prepare(")}
            freeze[viewer.UNDERLAY] = one("prepareConfirmationFrame(", viewer.FRAME)
            if page:
                scene = "viewer::(anonymous namespace)::composeScene("
                arms[viewer_page.ERROR] = arms[viewer.UNDERLAY]
                freeze[viewer_page.ERROR] = one(scene, viewer.FRAME)
        if joined:
            settings = one("prepareSettingsBands(")
            painted = one("RustActivityAdapter::deliverPaintedList(")
            require(painted in direct[settings], "Missing painted list delivery")
            arms["Wifi"] = {one("deliverWifi(")}
            transfer = one("deliverTransfer(")
            transfer_prepare = one(anon + "prepare(ListBandPresentation&, " + anon + "Operands&)")
            deferred = one("captureNetworkSleepList(")
            operands = one("captureListOperands(")
            prepare_list = one(anon + "SleepList::prepare(")
            require({deferred, transfer_prepare, list_delivery} <= direct[transfer] and operands in direct[deferred]
                    and prepare_list in direct[operands], "Missing deferred network list capture")
            arms["Transfer"] = {transfer}
            freeze["Transfer"] = one(anon + "freezeTransfer(")
            details = one("deliverDetailsBands(")
            arms["Details"] = {details}
            freeze["Details"] = one("deliverDetailsBands(", "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)")
            arms.update(RecordedList={settings}, Menu={one("deliverMenu(")},
                        Update={one("deliverUpdateBands(")}, Keyboard={one(anon + "freezeKeyboard(")})
            # ReaderListPresentation.cpp: a borrowed visit or copy, and the
            # percent popup's combined commands through the ordinary resources.
            list_visit = one(anon + "visit(XpReaderListDelivery&")
            loan = one("replayReaderList(")
            combined = one("deliverReaderList(")
            require(list_visit in direct[loan] and list_visit in direct[combined], "Missing reader list delivery")
            require((prepare, loan) in restored, "Charge the retained preparation frame")
            arms["ReaderList"] = {loan, combined}
            list_rows = app + "epub::children::displayed::list_rows"
            require(list_rows in direct[owners.READER_LIST], "Missing plain reader rows")
            freeze["ReaderList"] = one(anon + "LiveRows::freeze(")
            freeze["Wifi"] = one(anon + "freezeWifi(")
            freeze["Home"] = one(anon + "freezeHome(")
            freeze.update(RecordedList=one(anon + "freezePaintedRow("), Menu=one(anon + "MenuRows::freeze("),
                          Update=one("deliverUpdateBands(", "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)"),
                          Keyboard=one(anon + "SimpleBands::freeze("))
            dialogs = dialog_routes.Routes(direct, one)
            arms[dialog_routes.GROUP] = {dialogs.deliver}
            freeze[dialog_routes.GROUP] = freeze["Qr"]
            freeze[toolbar.LIST] = freeze["Qr"]
            picker = xtc.Routes(direct, one)
            arms[xtc.GROUP] = {picker.prepare}
            freeze[xtc.GROUP] = picker.freeze
            for group in owners.KO:
                arms[group] = {one("KOReaderBands::deliver(")}
                freeze[group] = one(anon + "freezeKo(")
        for choices in arms.values():
            require(choices <= direct[prepare], f"Missing replay arm {choices - direct[prepare]}")
        require(simple in direct[startup], "Missing startup delivery")
        bind("xp_ui_plan_scene", splash_text.RECORD, "ui_plan.rs:1558" if joined else "ui_plan.rs:1556")
    for callback in freeze.values():
        bind(record, callback, "ListBandPresentation.cpp:")
    walk = None
    if not native:
        walk = text_logs.Walk(functions, direct, blocks, traces, physical, data["task_logger_bytes"],
                              text_logs.reader((work / "firmware.elf").read_bytes()), resident=in_memory)
        selected = json.loads((work / "selected-production-chains.json").read_bytes())
        require(selected["elf_sha256"] == data["elf"], "Mixed text paint images")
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
        file, book = resident_decode.endings(frames, direct, traces, terminal, walk, size, rows, work, continuations)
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

        paint_paths = splash_text.paint_paths(direct, blocks, traces, terminal, descend, files=not in_memory)
        splash_edges[splash_text.RECORD, splash_text.DRAW], splash_proof = splash_text.choose(paint_paths, size, blocks)
        proof.append(dict(caller=splash_text.FACE, target=splash_text.GLYPH, source="textm/native.rs:702",
                          pcs=[pc for pc, _, _ in traces[splash_text.FACE]]))

    screenshot = app + "screenshot::"
    visit = screenshot + "visit"
    encode = screenshot + "encode"
    file = one("ScreenshotUtil::withFile(")
    raster = one("ResidentImageFrame::raster(")
    paint = one("ListBandPresentation::lendRows(", "::_FUN(void*, unsigned char*, int, int)")
    popup_action = one("ListBandPresentation::popup(void*")
    handlers = defaultdict(set)

    def callback(a, b, source):
        handlers[a].add(bind(a, b, source))

    joined_edges = defaultdict(lambda: defaultdict(set))
    if joined:
        def edge(group, a, b, source):
            joined_edges[group][a].add(bind(a, b, source))

        # The resource callback is a trait object on replay, unlike the
        # monomorphized live keyboard painter. Keep both frames.
        rebuild = app + "keyboard::replay::rebuild"
        resources = "<xp_ui::keyboard::owner::PaintResources<xp_ffi::app::keyboard::replay::Painter> as "
        stamp = one("ListBandPresentation::stamp(")
        edge("Keyboard", stamp, rebuild + "::draw", "ListBandPresentation.cpp:133")
        edge("Keyboard", rebuild + "::draw", one(resources, ">::paint"), "replay.rs:211")
        valid = one(anon + "SimpleBands::valid(")
        validate = one("ListBandPresentation::recordList(", "::_FUN(void*, unsigned long, unsigned long)")
        edge("Keyboard", "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
        edge("Keyboard", validate, valid, "ListBandPresentation.cpp:497")
        edge("Keyboard", valid, rebuild + "::valid", "SimpleScreenPresentation.cpp:350")
        edge("Keyboard", rebuild + "::valid", one(resources, ">::valid"), "replay.rs:208")
        leaf = one("freezeListLeaf(")
        for group, start in (("RecordedList", anon + "describePaintedRow("),
                             ("Menu", anon + "MenuRows::describe("), ("Update", "UpdateCanvas::describe(")):
            edge(group, one("captureListOperands("), one(start), "SleepListSource.cpp:111")
            if group != "RecordedList":
                edge(group, leaf, one(start, "SleepListLeaf const&)"), "SleepListSource.cpp:188")
        # The Rust record owns the labels of a plain list. The percent popup
        # lends the combined menu and popup labels (menu_underlay.rs: Layers).
        children = app + "epub::children::"
        reader_label = one(anon + "label(XpReaderListLabels const&")
        reader_leaf = one(anon + "describe(void*, XpUiCommand const&, SleepListLeaf&)")
        reader_valid = one(anon + "visit(XpReaderListDelivery&", "::_FUN(void*, unsigned long, unsigned long)")
        frozen_leaf = one(anon + "freezeLeaf(")
        require(reader_label in direct[reader_leaf] and reader_leaf in direct[frozen_leaf],
                "Missing reader list leaf")
        # The live callback paints each header itself. Every other row, and any row of
        # a copy, goes through describe.
        live_list = freeze["ReaderList"]
        header = one("ListBandPresentation::screenHeader(")
        library_header = one("freezeLibraryHeader(")
        reader_header = one(anon + "freezeReaderHeader(")
        library_leaf = one("describeLibraryLeaf(")
        require({library_header, reader_header, header, frozen_leaf} <= direct[live_list]
                and library_leaf in direct[reader_leaf], "Changed list headers")
        for target, text in (("Files", app + "files::device::paint::replay_label"),
                             ("Library", app + "library_list::session::paint::replay_label")):
            require(text in direct[children + "displayed::label"], f"Missing {target} labels")
        edge("ReaderList", reader_label, children + "displayed::label", "ReaderListPresentation.cpp:")
        edge("ReaderList", reader_label, one("<" + children + "menu_underlay::Layers>::label"),
             "ReaderListPresentation.cpp:")
        edge("ReaderList", "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
        edge("ReaderList", validate, reader_valid, "ListBandPresentation.cpp:497")
        edge("ReaderList", operands, reader_leaf, "SleepListSource.cpp:111")
        customs = [n for n in frames if n.startswith(reader_leaf) and n.endswith("::_FUN(GfxRenderer&, "
                   "ListBandPresentation&, XpUiCommand const&, XpUiRect, SleepListLeaf const&)")]
        require(len(customs) == 2, f"Review reader list leaves: {customs}")
        copied_header, = [n for n in customs if header in direct[n]]
        help_leaf, = set(customs) - {copied_header}
        helps = [n for n in frames if n.startswith(reader_leaf) and
                 n.endswith("_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")]
        require(len(helps) == 1, f"Review reader list help: {helps}")
        library_custom = [one(anon + "librarySleep" + kind + "(GfxRenderer&", "SleepListLeaf const&)") for kind in ("Header", "Mark")]
        for name in (*customs, *library_custom):
            bind(leaf, name, "SleepListSource.cpp:188")
        painters = "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)"
        library_paint = {one(n, painters) for n in (library_header, *library_custom)}
        for name in (helps[0], *library_paint):
            bind(stamp, name, "ListBandPresentation.cpp:133")
        # What each kind of record can reach below the shared callbacks. Without a
        # copy, the live callback has already painted the header.
        displayed_label = children + "displayed::label"
        reader_rows = dict(live={reader_header}, leaf={help_leaf}, copy={copied_header}, stamp={helps[0]},
                      labels=lambda n: "replay_label" not in n or n.startswith(children))
        list_kinds = {
            "reader": reader_rows, "list": reader_rows,
            "end": dict(reader_rows, live=set(), leaf=set(), copy=set(), stamp=set()),
            "finished": dict(reader_rows, live=set(), leaf=set(), copy=set(), stamp=set()),
            "files": dict(live={header}, leaf=set(), copy={header}, stamp=set(),
                          labels=lambda n: n == app + "files::device::paint::replay_label"),
            "library": dict(live={library_header}, leaf={library_custom[1]}, copy={library_custom[0]},
                            stamp=library_paint,
                            labels=lambda n: n == app + "library_list::session::paint::replay_label"),
        }
        # WifiPresentation.cpp:28-84 uses one label adapter for the
        # original commands and the network copy. SleepListSource.cpp:
        # 259-265 defers the latter's pixel preparation until teardown.
        wifi_valid = one("deliverWifi(", "::_FUN(void*, unsigned long, unsigned long)")
        edge("Wifi", "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
        edge("Wifi", validate, wifi_valid, "ListBandPresentation.cpp:497")
        require("xp_native_wifi_loan" in direct["xp_wifi_replay"] and prepare in direct["xp_wifi_replay"],
                "Missing Wi-Fi receipt loan or delivery")
        require("xp_wifi_presented_labels" in direct[one(anon + "describeWifi(")], "Missing Wi-Fi label adapter")
        wifi_stamp = anon + "stampWifi("
        wifi_draw = one(wifi_stamp, "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")
        edge("Wifi", one("captureListOperands("), one(anon + "describeWifi("),
             "SleepListSource.cpp:111")
        edge("Wifi", leaf, one(wifi_stamp), "SleepListSource.cpp:188")
        edge("Wifi", stamp, wifi_draw, "ListBandPresentation.cpp:133")
        for method in ("drawSubHeader", "drawHelpText"):
            edge("Wifi", wifi_draw, one("BaseTheme::" + method + "("), "WifiPresentation.cpp:")
        require("xp_wifi_replay_text" in direct[wifi_draw], "Missing Wi-Fi text adapter")
        # Transfer supplies two custom leaves. Sleep copies modules instead
        # of a QR painter, and can reconstruct the stamp after teardown.
        transfer_valid = one(anon + "prepare(ListBandPresentation&, " + anon + "Operands&)",
                             "::_FUN(void*, unsigned long, unsigned long)")
        edge("Transfer", "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
        edge("Transfer", validate, transfer_valid, "ListBandPresentation.cpp:497")
        describe = one(anon + "describeTransfer(")
        edge("Transfer", operands, describe, "SleepListSource.cpp:111")
        edge("Transfer", leaf, one(anon + "qr(GfxRenderer&"), "SleepListSource.cpp:188")
        transfer_stamp = anon + "stamp(GfxRenderer&"
        edge("Transfer", leaf, one(transfer_stamp), "SleepListSource.cpp:188")
        draw = one(transfer_stamp, "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")
        edge("Transfer", stamp, draw, "ListBandPresentation.cpp:133")
        for theme in ("BaseTheme", "LyraTheme"):
            edge("Transfer", draw, one(theme + "::drawSubHeader("), "TransferPresentation.cpp:69")
        edge("Transfer", "xp_assets_qr_bitmap", one(anon + "encode(void*, unsigned char const*"), "assets.rs:162")
        edge("Home", "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
        edge("Home", validate, one(app + "home::bands::valid"), "ListBandPresentation.cpp:497")
        edge("Home", one("captureListOperands("), one(anon + "homeSleepLeaf("), "SleepListSource.cpp:111")
        edge("Home", leaf, one(anon + "freezeHomeArt("), "SleepListSource.cpp:188")
        edge("Home", "xp_native_home_thumbnail_rows", one(app + "home_thumbnail::decode_cover_row"),
             "RustAppResources.cpp:125")
        services = home_services(functions, work)
        edge("Home", app + "home_books::thumbnail", services["thumbnail_path"], "home_books.rs:442")
        edge("Home", services["thumbnail_path"], "<xp_ffi::app::resources::Text>::receive::sink",
             "RustAppResources.cpp:251")
        edge("Home", "<xp_ffi::app::resources::Bitmap>::open", services["bitmap_open"], "resources.rs:267")
        art = "xp_app_home_record_art"
        edge("Home", art, services["bitmap_info"], "resources.rs:273")
        edge("Home", art, services["bitmap_close"], "resources.rs:279")
        pcs = home_icon_site(blocks[art], traces[art])
        joined_edges["Home"][art].add(services["icon_draw"])
        proof.append(dict(caller=art, target=services["icon_draw"], source="bands/sleep.rs:96", pcs=pcs))
        switch = home_kind_site(blocks[art], (work / "firmware.elf").read_bytes())
        bound = {pc for r in proof if r["caller"] == art for pc in r["pcs"]}
        require({pc for pc, _, _ in traces[art]} == bound | {switch}, "Unbound Home art callback")
        edge("RecordedList", leaf, one("freezeStatusPreview("), "SleepListSource.cpp:188")
        remap = anon + "describeRemapCaption("
        edge("RecordedList", leaf, one(remap, "SleepListLeaf const&)"), "SleepListSource.cpp:188")
        caption = one(remap, "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")
        edge("RecordedList", stamp, caption, "ListBandPresentation.cpp:133")
        for method in ("drawSubHeader", "drawHelpText"):
            edge("RecordedList", caption, one("BaseTheme::" + method + "("), "RustActivityAdapter.cpp:")
        # The temporary file loan can only wrap captureSleepList's full
        # operations. It has no detached underlay. The copied list installs
        # native Frozen pixels on each successful prepare.
        operands = one("captureListOperands(")
        copied_band = one("captureListOperands(", "#1}::_FUN(void*, int, int)")
        copied_release = one("captureListOperands(", "#1}::_FUN(void*)")
        copied_pixels = one("captureListOperands(", "#2}::_FUN(void*)")
        copied_prepare = one(anon + "SleepList::prepare(")
        copied_scratch = one("captureListOperands(", "#3}::_FUN(void*)")
        copied_bytes = one("captureListOperands(", "#4}::_FUN(void*)")
        require(f'<{freeze["Qr"]}>' in blocks[copied_prepare] and f'<{freeze["Details"]}>' in blocks[details],
                "Changed Details copy or live recorder")
        # Check the compiler's overload numbering against the installed
        # table. The once table lacks prepare and cannot service a loan.
        refs = re.findall(r"addi\s+.*?# (\w+) <captureListOperands\(.*::ops>", blocks[operands])
        require(len(refs) == 1, "Missing copied list operations")
        words = _elf_words((work / "firmware.elf").read_bytes(), int(refs[0], 16), 7)
        copied = (copied_band, copied_release, copied_prepare, copied_pixels, copied_scratch, copied_bytes)
        require(words and words[:6] == [int(functions[n]["address"], 16) for n in copied]
                and words[6] & 255 == 0, "Changed copied list operations")
        receipts["Details.inner"] = dict(address=refs[0], words=words)
        for visitor in visitors.values():
            bind(details, visitor, "PresentationSource.h:133")
        edge("Details", details, copied_scratch, "PresentationSource.h:92")
        edge("Details", details, copied_release, "PresentationSource.h:106")
        for caller, target, line in (
            ("xp_details_band", copied_band, 120),
            ("xp_details_prepare", copied_prepare, 138),
            ("xp_details_prepare", copied_release, 142),
            ("xp_details_release_pixels", copied_pixels, 127),
            ("xp_details_release", copied_release, 158),
        ):
            edge("Details", caller, target, f"details/page/replay.rs:{line}")
        edge("Details", operands, one(anon + "Surface::describe("), "SleepListSource.cpp:111")
        for name in frames:
            if name.startswith(anon + "Surface::describe(") and "::_FUN(" in name:
                if name.endswith("ListBandPresentation&, XpUiCommand const&, XpUiRect, SleepListLeaf const&)"):
                    edge("Details", leaf, name, "SleepListSource.cpp:188")
                elif name.endswith("XpGlyphTarget const*, XpUiCommand const*, XpUiRect)"):
                    edge("Details", stamp, name, "ListBandPresentation.cpp:133")
                elif name.endswith("SleepListLeaf const&)"):
                    edge("Details", copied_prepare, name, "SleepListSource.cpp:155")
                elif name.endswith("::_FUN(void*)"):
                    edge("Details", copied_prepare, name, "SleepListSource.cpp:144")
        require(len(joined_edges["Details"][leaf]) == 2 and len(joined_edges["Details"][stamp]) == 1
                and len(joined_edges["Details"][copied_prepare]) == 4, "Missing Details cover or HTML leaf")
        decoder = one(anon + "DetailsCover::prepare(")
        for codec in ("Jpeg", "Png", "Gif"):
            target = one(codec + "ToFramebufferConverter::decodeToFramebuffer(", "RenderConfig const&)")
            edge("Details", decoder, target, "DetailsSurface.cpp:179")

        # KOReaderBands.cpp:36-130 resolves the same operands on a visit
        # and on a detached copy. deliver at 131-140 leaves Bindings.header
        # null, so frozenTitle is only used during initial presentation.
        # koreader_view.rs:178-185,200-229 and xp_ui_koreader.h:161-169
        # limit the three non-shell resolvers to Title, Hints, Icon,
        # Label and Centered. Keep the ordinary Header edge on the leaf.
        # shell/paint.rs:254-294 can emit SearchTitle and Qr, not Centered.
        describe = one(anon + "describeKo(")
        custom = [n for n in frames if n.startswith((anon + "describeKo(", anon + "frozenTitle("))
                  and n.endswith("SleepListLeaf const&)")]
        def custom_leaf(callee):
            matches = [n for n in custom if n.startswith(anon + "describeKo(") and callee in direct[n]]
            require(len(matches) == 1, f"Review KO custom leaf for {callee}: {matches}")
            return matches[0]

        hints = custom_leaf(stamp)
        centered = custom_leaf(one("ListBandPresentation::text("))
        search = custom_leaf(header)
        qr = custom_leaf(one("QrUtils::freeze("))
        require(len(custom) == 5 and len({hints, centered, search, qr}) == 4, f"Review KO custom leaves: {custom}")
        footer = one(anon + "describeKo(", "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")
        ko = app + "koreader_view::paint::"
        shell = app + "catalog::shell::paint::"
        labels = {"KoSettings": "ko_settings", "ManualSync": "epub::manual_sync", "Catalog": "catalog::device"}
        for group in owners.KO:
            if group in owners.SHELLS:
                suffix = f"::<{owners.SHELLS[group]}>"
                resolver, check = shell + "bands::resolve" + suffix, shell + "valid_view" + suffix
            else:
                resolver, check = ko + "bands::resolve", ko + "valid"
                for line in (79, 80):
                    edge(group, ko + "text", app + labels[group] + "::paint::text", f"koreader_view.rs:{line}")
            edge(group, "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
            edge(group, validate, check, "ListBandPresentation.cpp:497")
            edge(group, one("captureListOperands("), describe, "SleepListSource.cpp:111")
            edge(group, describe, resolver, "KOReaderBands.cpp:40")
            for operation in ((hints, search, qr) if group in owners.SHELLS else (hints, centered)):
                edge(group, leaf, operation, "SleepListSource.cpp:188")
            edge(group, stamp, footer, "ListBandPresentation.cpp:133")
            edge(group, footer, one("BaseTheme::drawButtonHints("), "KOReaderBands.cpp:68")

        receipts["Dialog.tables"] = dialogs.bind(edge, bind, page and copies.lent(reader.ROWS),
                                                 (work / "firmware.elf").read_bytes(), blocks, functions)
        picker.bind(edge, refresh[0])
        # RustEpubResources.cpp: ToolbarCapture lends the saved labels and the five icons.
        capture_leaf = anon + "ToolbarCapture::describe("
        edge(toolbar.LIST, "xp_ui_plan_scene", one(anon + "SleepList::build(", "::_FUN(void*, unsigned long, unsigned long)"),
             "ui_plan.rs:1558")
        edge(toolbar.LIST, operands, one(capture_leaf), "SleepListSource.cpp:111")
        edge(toolbar.LIST, leaf, one(capture_leaf, "::_FUN(GfxRenderer&, ListBandPresentation&, XpUiCommand const&, "
             "XpUiRect, SleepListLeaf const&)"), "SleepListSource.cpp:188")
        icon, = (n for n in frames if n.startswith(capture_leaf) and (
            n.endswith("_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")
            or "{lambda(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)" in n))
        edge(toolbar.LIST, stamp, icon, "ListBandPresentation.cpp:133")
        bars = toolbar.Routes(functions, direct, traces, one, bind, reader.leaves(work), dialogs, reader.ROWS,
                              reader.ROW_SLOTS, visitors.values())
        option_tail = max((walk.deepen(tuple(chain[chain.index(bars.paint):]), row.get("terminal_extra", 0))
                      for row in rows.values() if bars.paint in (chain := row["chain"])), key=lambda t: size(t[0]) + t[1])

    if viewer.UNDERLAY in freeze:
        viewer_edges = defaultdict(set)
        for group, caller, target, source in viewer.bindings(frames, traces):
            (joined_edges[group] if group else handlers)[caller].add(bind(caller, target, source))
            viewer_edges[caller].add(target)
        viewer.check(direct, traces, viewer_edges)
        viewer.private(blocks)
        viewer_bridge, = arms[viewer.UNDERLAY]
        viewer_unused = viewer.packed(direct, viewer_edges)
        edge(viewer.UNDERLAY, paint_rows, one("ViewerPage::logical("), "ListBandPresentation.cpp:575")
        for painter in [n for n in frames if n.startswith("prepareConfirmationFrame(")
                        and n.endswith("::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")]:
            edge(viewer.UNDERLAY, stamp, painter, "ListBandPresentation.cpp:133")
        require(joined_edges[viewer.UNDERLAY][stamp], "Missing confirmation footer painter")
        if page:
            # viewer/device/diagnostic.rs lends its two callbacks for one record.
            scene_valid = one(scene, "::_FUN(void*, unsigned long, unsigned long)")
            edge(viewer_page.ERROR, "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
            edge(viewer_page.ERROR, validate, scene_valid, "ListBandPresentation.cpp:497")
            edge(viewer_page.ERROR, scene_valid, viewer_page.SCENE + "valid", "ViewerBands.cpp:55")
            edge(viewer_page.ERROR, stamp, viewer_page.SCENE + "resource", "ListBandPresentation.cpp:133")
    callback(visit, file, "app/screenshot.rs:")
    callback(file, encode, "ScreenshotUtil.cpp:")
    callback(encode, one("ScreenshotUtil::chunk("), "app/screenshot.rs:")
    callback(one("textsettings::Bands::prepare("), one(app + "epub::option_popup::text_settings::preview::layout"),
             "TextSettingsBands.cpp:")
    callback(freeze["TextSettings"], one(app + "epub::option_popup::text_settings::preview::record"),
             "TextSettingsBands.cpp:")
    if native:
        callback("<xp_ui::boot::view::View>::centered", one("BootSplashPresentation::textWidth("), "view.rs:")
    else:
        callback("<xp_ui::boot::view::View>::centered", app + "startup::build::{closure#0}", "view.rs:")
    describe_qr = anon + ("QrPresentation::describe(" if native else "describeQr(")
    for name in frames:
        if name.startswith(describe_qr) and name.endswith("SleepListLeaf const&)"):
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
    memory = ("::_FUN(unsigned char, unsigned int)", "::_FUN(unsigned char, unsigned char*)")
    reserve, release_strip = (one("rustAppResources(GfxRenderer&, MappedInputManager&)::", end) for end in memory)
    redraw_rows, freed = slots[USE][REDRAW_ROWS], one("core::ptr::drop_glue::<xp_ffi::app::scene::shown::Frame>")
    shown_visits = {redraw_rows, popups.LOAN_VISIT} | {v for v in visitors.values() if v.startswith("ScreenshotUtil::")}
    bind(feed, SHOWN_FEED, "display.rs:")
    border = screenshot + "feedback"
    for caller in (border, redraw_rows):
        callback(caller, refresh[0], "scene/shown.rs:")
        callback(caller, reserve, "app/resources.rs:")
    callback(redraw_rows, lend, "epub/render_physical.rs:")
    callback(border, render_operation, "epub/render_physical.rs:")
    callback(freed, lend, "epub/render_physical.rs:")
    callback(freed, release_strip, "app/resources.rs:")
    # Its value 1 never asks the shown source again (RustEpubResources.cpp: XP_EPUB_RENDER_CLEANUP).
    require("cleanup.value = 1;" in (ROOT / "rust/crates/xp-ffi/src/app/scene/shown.rs").read_text(),
            "Changed cleanup of the screenshot border")
    clean = to(render_operation, cleanup)
    clean = dict(zip(clean, clean[1:]))
    for visitor in visitors.values():
        bind(list_delivery, visitor, "ListBandPresentation.cpp:419")
        bind(rows_delivery, visitor, "PresentationSource.h:133")
        if visitor.startswith("ScreenshotUtil::"):
            callback(visitor, visit, "ScreenshotUtil.cpp:")

    takes = (popups.TAKES | set(owners.KO)) - set(list_frame.SCREENS)
    # A list that keeps its frame draws the popup below its own route. A list that
    # gives the frame away draws it, or lends its rows, after that route (popup_layer.py).
    callback(popups.POPUP_VISIT, popup_action, "overlay.rs:")
    callback(popups.LOAN_VISIT, redraw_rows, "overlay.rs:")
    bind(popups.LEND, redraw_rows, "ListBandPresentation.cpp:419")
    popup_facts = one("rustAppResources(", "{lambda(XpAppPopupFacts*)#1}::_FUN(XpAppPopupFacts*)")
    for caller, line in ((app + "popup::label", "popup.rs:"), (app + "popup::record_bar", "popup.rs:"),
                         (popups.OVER + "bounds", "overlay.rs:")):
        callback(caller, popup_facts, line)
    callback(popups.SAVED, one("ReaderOptionAccess::start("), "option_popup/layer.rs:")
    callback(popups.SAVED_PAINT, one("rustAppResources(", "{lambda(XpAppTheme*, XpUiUtilityFacts*)#1}::_FUN(XpAppTheme*, XpUiUtilityFacts*)"),
             "option_popup/saved.rs:")
    items = {popups.LABELS: popups.LAYER_ITEMS, popups.RECORD_LIST: popups.LIST_ITEM}
    list_uploads = {}
    if rust_lists:
        items[list_frame.RECORD] = list_frame.ITEM
        list_frame.bind(edge, callback, popup_facts, native_refresh, copies, aliases(work, functions.values()))
        copies.bind(edge, callback, reader.leaves(work)["render_orientation"],
                    {slot.partition(".")[0]: name for slot, name in slots[REPLAY].items()}, dialogs.base)
    for painter in items.values():
        bind(popups.RECORD_POPUP, painter, "record.rs:")
    dialog_request = one(popups.DIALOG)

    @cache
    def recorded(caller, leave=frozenset()):
        """Record one popup. `leave` names the option painters that this list never has."""
        def outgoing(n):
            if n == popups.RECORD_POPUP:
                return direct[n] | {items[caller]}
            if n == popups.TOOLBAR:
                return {dialog_request}  # layer.rs: live passes the constant request 0.
            return (direct[n] | handlers[n]) - leave
        return continuations(popups.RECORD_POPUP, outgoing, terminal, size, set())[None]

    adapter = one("PresentationSource::deliver(", "::_FUN(void*, unsigned char*, int, int)")
    if rust_lists:
        rows_again = descend(list_frame.FEED)
        for target, tail in ((popups.FAST, refresh), (native_refresh, refresh[1:])):
            list_uploads[list_frame.SUBMIT, target] = ((target, *tail, *display, *rows_again[0]), rows_again[1])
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

        # Sleep can invoke both saved recipes. Keep the Details loan and
        # its native copied list separate from the keyboard recorder.
        recorder = "Keyboard" if joined and group == "Sleep" else group
        arm = None
        if group == viewer_page.GROUP:
            arm, rows = rows, None
            require(arm in viewer_page.ARMS, "Follow one base of the viewer at a time")
            recorder = arm if arm == viewer_page.ERROR else viewer.UNDERLAY
        labelled = group in reader.GROUPS or arm in (viewer_page.IMAGE, viewer_page.ERROR)

        def outgoing(n, visitor=visitor, copied=False):
            if root in kept_routes.RUST:
                known = kept_routes.recording(root, n, direct[n])
                if known is not None:
                    return known
            if n == root and group in list_frame.SCREENS and (visitor or late):
                return list_frame.once(root, direct[n], direct)
            if group in list_frame.SCREENS or group in list_frame.COPIES:
                known = list_frame.outgoing(n, direct[n] | handlers[n], joined_edges[group], visitor)
                if known is not None:
                    return known
            if rows and slot in kept_slots:
                known = kept_readers.outgoing(n, rows)
                if known is not None:
                    return known
            if rows and rows != "reader" and n == root and slot not in kept_slots:
                return {list_rows}  # Only the reader's percent popup rebuilds its rows.
            if rows and rows != "reader" and n == prepare:
                return {loan}  # list_rows sends the 32-byte loan, never the percent resources.
            if rows:
                kind = list_kinds[rows]
                if n == live_list:
                    return (direct[n] - {header, reader_header, library_header}) | kind["live"]
                if n == reader_leaf and rows != "library":
                    return (direct[n] | joined_edges[group][n]) - {library_leaf}
                if n == leaf:
                    return (direct[n] - {header}) | kind["leaf"] | (kind["copy"] if repeat else set())
                if n == stamp:
                    return direct[n] | handlers[n] | kind["stamp"]
                if n == displayed_label:
                    return {c for c in direct[n] if kind["labels"](c)}
                if n == reader_label and rows != "reader":
                    return direct[n] | {displayed_label}
            if n == popups.POPUP_VISIT and group in takes:
                return direct[n]  # The list gives its frame away.
            if n == popups.LOAN_VISIT and group in takes:
                return direct[n]
            if ready and n == "xp_keyboard_prepare":
                return set()
            if joined and ready and n == "xp_details_prepare":
                return {copied_prepare}
            if joined and ready and n == copied_prepare:
                return set()  # Already has pixels (SleepListSource.cpp:168).
            if joined and n == settings and group == "RecordedList":
                return {painted}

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
                known = bars.outgoing(group, n, visitor)
                if known is not None:
                    return known
            if page and ready and n in page.prepares | dictionary.PREPARES:
                return set()  # The first capture still holds its strip.
            if page and group in dictionary.GROUPS:
                children = direct[n] | handlers[n]
                if n == raster and visitor:
                    children |= {resident_paint(visitor)}
                return shown.outgoing(n, children, group, visitor, root, sites.get(n, ()))
            if not native and n == prepare:
                if group == "Message" and not repeat:
                    return {simple}  # Repeat capture requires an output, never a visitor.
                return arms.get(recorder, direct[n])
            if not native and n == startup:
                return {simple}
            if group == xtc_page.GROUP and n == "xp_ui_plan_scene":
                return page.xtc.plan  # The error page records its one label itself.
            if n == "xp_ui_plan_scene":
                # A replay recorder does not install the EPUB status painter.
                if group == "Splash" and not native:
                    return {splash_text.RECORD}
                return {record} | joined_edges[recorder][n]
            if n == record:
                if group == "Details":
                    return {freeze["Qr" if copied or repeat or root != "xp_details_replay" else "Details"]}
                if repeat and (group in ("RecordedList", "Menu", "Update", "Home", "Message", "ReaderList", xtc.GROUP) or group in owners.KO):
                    return {freeze[group], freeze["Qr"]}  # Shared SleepList::freeze for an owned label.
                return {freeze[recorder]} if recorder in freeze else set(freeze.values())

            if group == toolbar.LIST and n.startswith("freezeListLeaf("):
                # ToolbarCapture::describe (RustEpubResources.cpp) knows one custom icon
                # and labels, whose kind keeps its default Text (SleepListSource.h).
                return {one("ListBandPresentation::text(")} | joined_edges[group][n]
            if group == "Message" and n.startswith("freezeListLeaf("):
                return {one("ListBandPresentation::text(")}  # SimpleScreenPresentation.cpp:491-495.
            children = direct[n] | handlers[n] | joined_edges[recorder][n]
            if recorder == viewer.UNDERLAY:
                children -= viewer_unused.get(n, set())
            if arm:
                children = viewer_page.outgoing(n, children, arm, page.native, page.visit if visitor else None, viewer_bridge)
                if n == raster and visitor:
                    children |= {resident_paint(visitor)}
            if joined and group == xtc.GROUP:
                children = picker.outgoing(slot, n, children, repeat)
            if page and labelled and slot != "EpubPage." + PAINT:
                return page.outgoing(n, children, visitor, root, sites.get(n, ()), arm)
            if joined and group == "Transfer":
                # SleepRows.cpp:8-12 sets forSleep even on a single pass.
                # scene/overlay.rs, xp_popup_layer_rows, forwards it to the root.
                # TransferPresentation.cpp:167-168 returns the copy result
                # directly, so there is no immediate fallback on failure.
                if n == transfer and repeat:
                    children -= {transfer_prepare, list_delivery}
                if n == operands:
                    # SleepListSource.cpp:236,262-266 passes deferPixels=true.
                    # Preparation runs later, outside this callback.
                    children.discard(prepare_list)
            if joined and group == "Details":
                if n in arms[group] and repeat:
                    # DetailsSurface.cpp:302-313 returns from either copy
                    # path before the plain resource recorder or visitor.
                    children.difference_update((one("RustActivityAdapter::replayFrame("),
                                                copied_release, copied_scratch))
                if n == copied_prepare:
                    # Both calls to captureSleepList in Details use the
                    # null default (SleepListSource.h). The check at
                    # SleepListSource.cpp:133 never installs an underlay.
                    children.discard(one("ListBandPresentation::useDetachedUnderlay("))
                if n == reset:
                    # No underlay. A SleepList destructor only resets its
                    # Frozen pixels. The producer's local release is
                    # inlined in deliverDetailsBands and bound above.
                    return {frozen_release}
                if n == details and visitor:
                    children.add(visitor)
            if joined and not repeat and (group in ("RecordedList", "Menu", "Update", "Home", "ReaderList") or group in owners.KO):
                children.discard(capture_list)
                if group == "RecordedList" and n == leaf:
                    # RustActivityAdapter.cpp:325-333 handles the header
                    # before the generic leaf. A repeat copy uses both.
                    children.discard(header)
            if joined and group == "Wifi" and not repeat:
                children.discard(one("captureNetworkSleepList("))
            if joined and group == "Keyboard" and n == reset:
                # freezeKeyboard transfers the inner frame with take(),
                # leaving its local rows empty even on the success path.
                return set()
            # Release 3 BootSplashPresentation.cpp:54-66 constructs a fresh
            # frame without replay(receipt). With no original it cannot
            # restore popups (ListBandPresentation.h:150,221 and .cpp:401).
            if native and group == "Splash" and n == list_delivery:
                children.discard("ListBandPresentation::restorePopups()")
            if native and n == root and group == "Message" and not repeat:
                children.discard(capture_list)
            list_visitor = group not in ("Qr", "Dialog", toolbar.LIST) and not (native and group == "Splash")
            if n == list_delivery and late and group in takes:
                # The Finish step adds the popups after this route has returned.
                children.discard(popups.RESTORE)
                children.discard(one("ListBandPresentation::releaseDetachedRows("))
            if n == list_delivery and visitor and list_visitor:
                # A live visit defers restore until the visitor asks for pixels.
                children.discard("ListBandPresentation::restorePopups()")
                children.discard(one("ListBandPresentation::releaseDetachedRows("))
            # Only native list rows supply the popup action. The Rust rows
            # and PresentationSource::deliver both publish null in that slot.
            if group in ("Qr", "Splash", "Sleep", "Popup", "Keyboard", "Dialog", *toolbar.GROUPS):
                children.discard(popup_action)
            if n == raster and visitor:
                children.add(resident_paint(visitor))
            if visitor and ((n == list_delivery and list_visitor) or n == rows_delivery or any(
                    funcs[0].startswith((app + "scene::list::deliver", app + "sleep_device::rows::replay::"))
                    for _, funcs, _ in traces[n])):
                children.add(visitor)
            # A new Rust owner can also call the visitor directly.
            if slot and not native and visitor and n == root and ((group not in arms and group != "Home") or group == "Keyboard"):
                if group == "Keyboard":
                    bind(n, visitor, "keyboard/replay.rs:129")
                if traces[n]:
                    children.add(visitor)
            for site in sites.get(n, ()):
                kind = site["kind"]
                if group in toolbar.GROUPS:
                    children.update(bars.rows(group, n, kind))
                    continue
                if group == dialog_routes.GROUP and kind in dialog_routes.OPERATIONS:
                    rows_below = dialogs.detached(n, kind)
                    if rows_below is not None:
                        children.update(rows_below)
                        continue
                if group == "Details" and n == details:
                    # The inlined deliver/reset calls are bound above.
                    continue
                if kind == PAINT and group in list_frame.SCREENS:
                    children.add(list_frame.PAINT)
                elif kind == PAINT and group == "Details":
                    children.update((paint, adapter))
                elif group == "Details" and kind == "band" and n == copied_band:
                    children.add(frozen_band)
                elif group == "Details" and kind == "band" and n == adapter:
                    children.add(copied_band)
                elif group == "Details" and n == copied_scratch and kind == "redrawScratch":
                    children.add(one("ListBandPresentation::releaseDetachedRows(", "#2}::_FUN(void*)"))
                elif group == "Details" and n == copied_pixels and kind == "releasePixels":
                    continue  # No detached underlay (DetailsSurface.cpp:306).
                elif kind == PAINT and group == "Keyboard":
                    children.add("xp_keyboard_paint")
                elif kind == PAINT and group in LIST_DELIVERY:
                    children.add(paint)
                elif kind == PAINT and (group in ("Qr", "Popup", "Dialog") or native and group == "Splash"):
                    children.add(adapter)
                elif kind == PAINT and group in ("Splash", "Sleep"):
                    owner = "Detached." if group == "Splash" else "Sleep."
                    children.update(name for key, name in slots[PAINT].items() if key.startswith(owner))
                elif joined and n == adapter and group == "Popup":
                    continue  # End this prefix at the adapter, extend through Snapshot::band below.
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
                        # Only the two toolbar receipts lend these (epub/toolbar_bands/{direct,pending}.rs).
                        targets_here -= {toolbar.PAINT, toolbar.PENDING_PAINT}
                    if joined and ready and group == "Sleep" and kind == "release" and site["mode"] == "sleep":
                        # During a teardown visit, Rows::prepare can reset
                        # the direct loan only on failure (sleep_rows.rs:
                        # 79-99). An unreleased SleepList succeeds without
                        # rebuilding. Keep popup resets and later rebuilds.
                        targets_here.discard("xp_details_release")
                    if joined and group in LIST_DELIVERY | {"Qr", "Splash", "Details", "Dialog"}:
                        # None of these frames owns a keyboard underlay
                        # (SleepListSource.h default, simple and list constructors).
                        targets_here -= owners.KEYBOARD_SLOTS
                    if joined and group in LIST_DELIVERY | {"Qr", "Splash", "Keyboard", "Details", "Dialog"}:
                        # Fresh list frames and the inner frozen copy never
                        # install a repeatable detached underlay.
                        targets_here -= owners.COVER_SLOTS | set(list_frame.COPY.values())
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
        elif joined and root == "xp_details_replay" and not repeat:
            # A single request may take either route. The live recorder
            # goes through replayFrame (RustActivityAdapter.cpp:257-269).
            # SleepList::build always binds SleepList::freeze and a null
            # visitor (SleepListSource.cpp:159-163). The adapter calls the
            # visitor only after the copy returns (DetailsSurface.cpp:317).
            nested[copied_prepare] = continuations(
                copied_prepare, lambda n: outgoing(n, None, True), terminal, size, symbols, feed, file_edges)
        elif joined and group != "Details" and not labelled and group not in dictionary.GROUPS + toolbar.GROUPS:
            # A sleep recheck can call the outer cover table. The inner
            # operations use SleepList, independently of the visiting owner.
            nested = {name: behind(key, None, True, ready)
                      for entries in slots.values() for key, name in entries.items() if name in owners.COVER_SLOTS}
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
        if joined and group == dialog_routes.GROUP:
            below, tails = dialogs.parents(behind, root)
            nested.update(below)
        if joined and group in toolbar.GROUPS:
            nested, tails = bars.below_receipt(behind, root, descend, option_tail, size)
        if rust_lists:
            if group in list_frame.BELOW:
                # The rows of the parent can be rebuilt, as below a native dialog.
                below, rebuilt = dialogs.parents(behind, dialogs.prepare)
                nested.update(below)
                ends = {target: {None: tail} for (_, target), tail in rebuilt.items()}
                nested.update({name: tail for name, tail in ends.items() if name != dialogs.reset})
            stored, own = copies.endings(behind, group, root, size)
            nested, tails = list_frame.Lazy({**nested, **stored}), {**tails, **own}
        # The page level draws messages and progress over the end page, never options.
        # A kept list holds a copy of its options (kept_list.rs: own_options).
        leave = (frozenset((popups.LIVE, popups.SAVED)) if rows == "end" else
                 frozenset((popups.LIVE,)) if slot in kept_slots else frozenset())
        above = {(popups.RECORD_LIST, popups.RECORD_POPUP): recorded(popups.RECORD_LIST, leave)}
        above = {**above, **list_uploads}
        if root in kept_routes.RECORDED:
            # A list with options on it is not kept (scene/list/memo.rs: keep).
            above[list_frame.RECORD, popups.RECORD_POPUP] = recorded(list_frame.RECORD, frozenset((popups.LIVE, popups.SAVED)))
        return continuations(root, outgoing, lambda n: None if n in resident_edges else terminal(n),
                             size, symbols if slot else {adapter}, feed, file_edges | above | tails, nested)

    # displayedSource() can point to an owned popup. presentationSource()
    # already unwraps it (GfxRenderer.h:257-264).
    overlay = {n: (owned, popup, capture) for n in replay
               if n.startswith(("xp_native_sleep_capture", "ScreenshotUtil::", "SerialScreenshotState ",
                                "rustEpubResources("))}
    require(popup in frames and capture in direct[popup], "Changed rows of a popup layer")

    if joined:
        # The live popup visitor runs after capture returns. The generic
        # delivery adapter borrows the snapshot and reads its parent band.
        for caller in sorted(live & overlay.keys()):
            visitor = visitors[caller]
            bind(popup, visitor, "overlay.rs:")
            tail, extra = behind(None, visitor)[adapter]
            require(not extra and underlay in direct[popups.LEND_PAINT], "Unexpected terminal charge at popup adapter")
            # The layer lends its rows with its own callback, which has the place of the adapter.
            tail = tuple(popups.LEND_PAINT if n == adapter else n for n in tail)
            for task, path in paths[caller]:
                paths.setdefault(underlay, []).append((task, (*path, owned, popup, *tail, underlay)))

    if joined:
        given, extra = behind(toolbar.PENDING + "." + toolbar.RELEASED, None)[None]
        require(size(settle + given) + extra <= size(redraw), "Charge the toolbar release")
        # A visit of the pending rows can itself settle the baseline (pending.rs: borrow).
        for caller, visitor in sorted(visitors.items()):
            if finish not in reachable(direct, {visitor}):
                continue
            for root in toolbar.ROOTS:
                for task, path in sorted(set(paths[caller])):
                    if not owners.exclusion(path, "visit", root):
                        paths[finish].append((task, (*path, root, toolbar.BORROW, *to(visitor, finish))))

    if joined:
        chapters.update(dialogs.entries(page.capture))
        chapters.update(bars.entries())
        entries = picker.entries()
        chapters.update({xtc.GROUP + "." + name: n for name, n in entries.items()})
        found = prefixes(rows, callers, set(entries.values()))
        chapters[xtc.GROUP + ".rows"] = paint_rows
        # The refresh reads the installed list while present() is live.
        feed_path = (*to(entries["render"], picker.refresh), *refresh, *display, list_feed)
        live_rows = behind(xtc.GROUP + ".rows", None)[None][0]
        chapter_routes = xtc.routes(found, entries, behind, size, feed_path + live_rows)
        chapter_report = dict(elf=data["elf"], routes=chapter_routes)
        used_names = {n for r in chapter_routes for n in r["chain"]}
        chapter_report["frames"] = {n: frames[n] for n in sorted(used_names)}
        (out / "xtc-chapters.json").write_text(json.dumps(chapter_report, sort_keys=True) + "\n")

    # The upload of a popup above a list paints that list again, with its new popup.
    # A list with a lent raster below its rows keeps its frame (outlivesRoute()).
    painted_again = descend(paint_rows) if joined else None
    popup_uploads = {}
    if joined:
        for target, tail in ((popups.FAST, refresh), (native_refresh, refresh[1:])):
            bind(popups.SUBMIT_FRAME, target, "ListBandPresentation.cpp:889")
            popup_uploads[popups.SUBMIT_FRAME, target] = ((target, *tail, *display, list_feed, *painted_again[0]), painted_again[1])

    @cache
    def step(name, leave):
        """The Popup or Finish step of a frame whose route has returned."""
        uploads = {target for _, target in popup_uploads}
        return continuations(name, lambda n: direct[n] | handlers[n] | (uploads if n == popups.SUBMIT_FRAME else set()),
                             terminal, size, set(), None, file_edges | popup_uploads | {
                                 (popups.RECORD_LIST, popups.RECORD_POPUP): recorded(popups.RECORD_LIST, leave)})[None]

    @cache
    def lent(leave):
        """The Lend step: the saved popups, then the redraw with the frozen rows."""
        below = behind(None, redraw_rows)
        chain, extra = descend(paint_rows)
        rows_below = tuple(paint if n == adapter else n for n in below[adapter][0])
        saved, more = step(popups.RESTORE, leave)
        return (((popups.LEND, *saved), more), ((popups.LEND, *below[None][0]), below[None][1]),
                ((popups.LEND, *rows_below, *chain), extra))

    def after(slot, chain, late, rows):
        """The function that keeps a frame, and each of its next steps."""
        if slot.partition(".")[0] not in takes:
            return chain, ()
        start, endings = popups.keeper(chain), []
        for leave in {frozenset((popups.LIVE, popups.SAVED)) if row == "end" else frozenset() for row in rows}:
            if chain[-1] == popups.ASK:
                endings.append(step(popups.SEND_FRAME, leave))
            elif chain[-1] == popups.VISIT:
                endings.extend(lent(leave))
            elif late:
                endings.append(step(popups.FINISH, leave))
        return start, endings

    def measured(exclude=None):
        return measure(paths, sites, slots, visitors, overlay, behind, after, size, exclude, list_refreshers)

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
        painters = prefixes(rows, callers, set(dialog_routes.WRITERS))
        dialog_rows = dialogs.measure(paths, sites, painters, to, behind, size)
        toolbar_rows = list(bars.measure(paths, sites, behind, size,
                                         lambda chain: owners.pixels_ready(chain, "xp_details_prepare")))
        # The other kind of owned presentation: a list kept while the next screen opens.
        kept_ports = {kind: names - set(receipts["popup"].values()) for kind, names in kept_ports.items()}
        kept_ends.update(kept_routes.chunks(direct, descend, size))
        kept_ends.update(kept_routes.card(direct, physical["roots"], frames))
        kept_lists, receipts["KeptList"] = kept_routes.owners(functions, (work / "firmware.elf").read_bytes(), kept_ports)
        for name, group in kept_lists.items():
            deliver, strip, where = kept_routes.DELIVERY[name]
            bind(owned, name, "PresentationSource.h:")
            lending = kept_routes.lending(name)
            require(deliver in direct[lending[-1]] and strip in frames, f"Changed delivery of {name}")
            if name in kept_routes.RECORDED:
                closure, rebuild = kept_routes.RECORDED[name]
                require(kept_routes.LEND in direct[name], f"Changed rebuild of {name}")
                callback(kept_routes.LEND, closure, "scene/kept_list.rs:")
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
                    pixels, extra = behind("RecordedList.pixels", None, True)[None]
                    # The adapters copy one strip. Only their frames differ.
                    path = tuple(paint if n == adapter else n for n in below[adapter][0])
                    yield (*lending, deliver, *path, *pixels), extra

        kept_readers = kept_routes.ReaderLists(direct, prepare, combined, reader_label, bind)

        def kept_rebuild(name, group):
            for kind in kept_routes.ReaderLists.ENTRY if group == "ReaderList" else (None,):
                tail, extra = behind(group + ".kept.rebuild", None, False, False, kind)[None]
                require(popups.LIVE not in tail, f"A kept list has no live popup: {name}")
                yield kind or group, tail, extra

        kept_rows = list(kept_routes.measure(replay, paths, visitors, kept_lists, (owned,), kept_rebuild,
                                             kept_delivery, size))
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
        dialog_routes.join(report, toolbar_rows, "toolbar")
        dialog_routes.join(report, kept_rows, "kept list")
        dialog_routes.join(report, layer_rows, "popup layer")
    if in_memory:
        # The full run writes the evidence. This one only needs the totals.
        (out / "replay-resident.json").write_text(json.dumps(dict(elf=data["elf"], routes=report["routes"],
                                                                 tails=report["tails"], picture_decode=picture,
                                                                 matched=matched_totals(rows, report["routes"])), sort_keys=True) + "\n")
        return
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
    used.update(v for result in (raw, report) for tail in result["tails"] for v in tail["chain"])
    report.update(elf=data["elf"], slots=slots, sites=sites, bindings=proof,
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
