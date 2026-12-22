"""Continue the X3 task routes through stored renderer callbacks."""

from collections import defaultdict
from functools import cache
import json
from pathlib import Path
import re
import subprocess
import sys

from graph_inventory import graph, reachable
from linked import ConfigError, _elf_words, digest, require
import replay_owners as owners
import splash_text

POLICY = Path(__file__).resolve().parents[2] / "scripts/rust_ports/policy.txt"
REPLAY = "PresentationSource.replay"
PAINT = "PresentationRows.paint"
FEED = "DisplaySource.paint"
PLANE = "DisplayPlaneSource.paint_plane"
FROZEN = ("band", "release", "redrawScratch", "planBytes")
OPTIONAL = ("prepare", "releasePixels")
LIST_DELIVERY = {"Message", "TextSettings", "Crash", "RecordedList", "Menu", "Update"}
LIMITS = {"loop": 8192, "render": 6656}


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
        table, _, operation = kind.partition(".")
        if table in ("Basic", "Prepared", "DetachedRows"):
            allowed = (*FROZEN, *OPTIONAL) if table == "DetachedRows" else FROZEN
            require(operation in allowed, f"Unknown replay slot {slot}")
            kind = operation
        else:
            require(kind in (REPLAY, PAINT, FEED, PLANE), f"Unknown replay slot {slot}")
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
    if function.startswith("PresentationRows::paintRows("):
        return PAINT, "paint"
    if function.startswith("DetachedRows::"):
        method = function.split("::")[1].split("(")[0]
        if method in (*FROZEN, *OPTIONAL, "reset"):
            return ("release" if method == "reset" else method), "detached"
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
                if kind in OPTIONAL and kind not in slots:
                    continue  # Older policies have only native repeatable recipes.
                names = [] if mode == "keyboard" or (native and kind != REPLAY) else targets(slots, kind)
                sites[caller].append(dict(pc=pc, kind=kind, mode=mode, source=locations, targets=names))
    seen = {row["kind"] for group in sites.values() for row in group}
    require(set(slots) - {PLANE} <= seen, f"Missing linked dispatch: {set(slots) - seen}")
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
            if any("wifi_owner::effects::" in q and q.endswith(">::connected") for q in path):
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


def continuations(root, outgoing, terminal, size, symbols, upload=None, edge_tails=None):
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
                # read clears popupsDeferred (ListBandPresentation.cpp:414,835).
                if uploaded and child == "ListBandPresentation::restorePopups()":
                    continue
                # Only the exact recorder edge can use a command-specific bound.
                if edge_tails and (n, child) in edge_tails:
                    tails = {None: edge_tails[n, child]}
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


def measure(paths, sites, slots, visitors, overlay, behind, size, exclude=None):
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
                    for slot, root in slots[kind].items():
                        if exclude and (kind == REPLAY or root in owners.KEYBOARD_SLOTS):
                            reason = exclude(chain, site["mode"], root)
                            if reason:
                                skipped[root] = reason
                                continue
                        if kind == FEED:
                            if "xp_ffi::app::scene::list::present" in chain and slot.startswith("Sleep"):
                                continue
                            if any("sleep_device" in v for v in chain) and slot.startswith("List."):
                                continue
                        args = (slot, use, "xp_native_sleep_capture" in chain)
                        if exclude and owners.pixels_ready(chain, root):
                            args += (True,)
                        for target, (tail, extra) in behind(*args).items():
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
                                        targets=alternatives,
                                        total=max(v["total"] for v in alternatives.values())))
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
    connect(app + "take_screenshot", one(anon + "appRuntime()::{lambda(XpAppScreenshot", "*))"), "screenshot.rs:43")
    # GUI.drawPopup is virtual. The linked X3 image has one implementation
    # and two live native dispatchers (the plugin toast and the sleep join).
    theme = one("BaseTheme::drawPopup(")
    toast = one("pluginevents::(anonymous namespace)::Delivery::operation(")
    joining, = [n for n, calls in traces.items() if n.startswith("SleepNetwork::join(")
                and any("main.cpp:403" in l for _, _, loc in calls for l in loc)]
    connect("xp_ffi::plugin::drain::replay", toast, "delivery.rs:134")
    connect(toast, theme, "PluginEvents.cpp:441")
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


def shared_terminals(data, physical, frames, size):
    """Reuse the screen audit's checked render, font and SD continuations."""
    shared = defaultdict(list)
    for row in data["routes"].values():
        chain = row["chain"]
        for i, n in enumerate(chain):
            if n.startswith(("ListBandPresentation::screenHeader(", "ListBandPresentation::text(",
                             "ListBandPresentation::footer(", "ListBandPresentation::submitPopup(",
                             "ListBandPresentation::recordPopups(", "xp_ffi::app::text_paint::draw",
                             "GfxRenderer::", "xp_native_sd_", "xp_font_", "xp_ffi::font", "heap_caps_",
                             "<xp_ffi::app::abi::Resources>::text_width",
                             "<xp_layout::para::paragraph::Metrics>::", "xp_ffi::page_render::direct::record",
                             "xp_shape_visual", "xp_ui_plan_text", "<xp_ffi::app::text_fit::Fit>::",
                             "<xp_ffi::text_run::Run>::", "<xp_core::textm::native::Engine>::")):
                shared[n].append((tuple(chain[i:]), row.get("terminal_extra", 0)))

    @cache
    def terminal(n):
        if n in shared:
            return max(shared[n], key=lambda pair: size(pair[0]) + pair[1])
        if n == "HalFile::~HalFile()":
            return (n,), physical["roots"]["HalFile::close()"]["returning"]["bytes"]
        if n.startswith("logPrintf("):
            return (n,), data["task_logger_bytes"] - frames[n]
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


def joined_bindings(functions, blocks, elf):
    """Require the actual receipt writers, including the four-word keyboard dispatch prefix."""
    writers = {
        "xp_recorded_list_replay": "<xp_ffi::app::settings::painted::Frame>::prepare",
        "xp_menu_replay": "xp_ffi::app::startup::replay::menu::record",
        "xp_update_replay": "xp_ffi::app::updates::paint::replay::prepare",
        "xp_keyboard_replay": "<xp_ffi::app::keyboard::NativeHost as xp_ui::keyboard::owner::Host>::paint::<",
        "xp_keyboard_paint": "xp_keyboard_replay",
    }
    evidence = {}
    for symbol, writer in writers.items():
        ref = f'# {functions[symbol]["address"]} <{symbol}>'
        refs = [line for n, body in blocks.items() if n.startswith(writer)
                for line in body.splitlines() if ref in line and "addi" in line]
        require(refs, f"Missing linked receipt {writer} -> {symbol}")
        evidence[symbol] = refs
    refs = re.findall(r"addi\s+a2,.*?# (\w+) <xp_ffi::app::keyboard::replay::KEYBOARD>",
                      blocks["xp_keyboard_replay"])
    require(len(refs) == 1, "Missing keyboard adoption table")
    address = int(refs[0], 16)
    names = ["xp_keyboard_" + op for op in ("band", "release", "prepare", "release_pixels")]
    words = _elf_words(elf, address, 7)
    require(words and words[:6] == [int(functions[n]["address"], 16) for n in names] + [0, 0]
            and words[6] & 255 == 0, "Changed keyboard operations table")
    evidence["KEYBOARD"] = dict(address=refs[0], words=words)
    return evidence


def native_bindings(functions, blocks):
    """Release 3 stores a two-word source (PresentationSource.h:106-110).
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


def qualify(out, prefix, native=False):
    work = out / "stack/candidate/default"
    data = json.loads((out / "simple-screen-stack.json").read_bytes())
    physical = json.loads((out / "sleep/RESULT.json").read_bytes())
    require(data["elf"] == physical["elf_sha256"], "Mixed replay images")
    require(digest(work / "firmware.elf") == data["elf"], "Stale replay ELF")
    rows = data["routes"]
    functions, direct, _, blocks = graph(work)
    frames = {n: r["frame"] for n, r in functions.items()}
    native_refs = {}
    if native:
        slots, native_refs = native_bindings(functions, blocks)
    else:
        slots = bindings(POLICY.read_text().splitlines(), frames)
    symbols = {name for group in slots.values() for name in group.values()}
    joined = not native and bool(set(owners.JOINED.values()) & frames.keys())
    if joined:
        owners.check_joined_slots(slots)
        owners.check_sources()
        owners.check_joined_sources()
        receipts = joined_bindings(functions, blocks, (work / "firmware.elf").read_bytes())
    traces = indirect_sites(blocks, work / "firmware.elf", prefix)
    sites = inventory(slots, traces, native)
    size = costs(frames, {(r["caller"], r["callee"]) for r in data["restored"]})
    proof = []

    @cache
    def one(start, end=None):
        matches = [n for n in frames if n.startswith(start) and
                   (n.endswith(end) if end else "::{lambda" not in n)]
        require(len(matches) == 1, f"Expected one {start} ... {end}: {matches}")
        return matches[0]

    def bind(caller, target, source):
        pcs = [pc for pc, _, loc in traces[caller] if any(source in l for l in loc)]
        require(pcs and target in frames, f"Missing {source}: {caller} -> {target}")
        proof.append(dict(caller=caller, target=target, source=source, pcs=pcs))
        return target

    def find(kind):
        return {n for n in sites if any(s["kind"] == kind for s in sites[n])}

    app = "xp_ffi::app::"
    anon = "(anonymous namespace)::"
    if joined:
        # SimpleScreenPresentation.cpp:685-691 takes the native Frozen
        # operations, never the outer keyboard recipe or Rust list table.
        # The keyboard builds a new frame without useDetachedUnderlay.
        frozen_band = one("ListBandPresentation::Frozen::band(")
        frozen_release = one("ListBandPresentation::releaseDetachedRows(", "#1}::_FUN(void*)")
        inner = {"band": frozen_band, "release": frozen_release}
        for caller, group in sites.items():
            for site in group:
                if site["mode"] == "keyboard":
                    site["targets"] = [bind(caller, inner[site["kind"]], "replay.rs:")]
        owners.check_joined_sites(sites)
    callers = task_callers(direct, traces, one, bind)
    replay = find(REPLAY)
    # Guard against a stripped or newly unrecognised inlined site. The
    # actual set can grow without changing this floor or the target set.
    for start in ("xp_native_sleep_capture", "SerialScreenshotState writeSerialScreenshot",
                  "rustEpubResources(", "ReaderOptionAccess::request(", "ScreenshotUtil::withSource(",
                  "restorePopupUnderlay(", anon + "PopupPresentation::capture(", anon + "drawSourcePopup("):
        require(any(n.startswith(start) for n in replay), f"Missing stored replay in {start}")
    capture = one(anon + "PopupPresentation::capture(")
    # A transient popup can retain the original source, not another popup (PopupPresentation.cpp).
    owned = one("OwnedPresentation::visit(")
    popup = one(anon + "PopupPresentation::rows(")
    bind(owned, popup, "PresentationSource.h:")
    require(capture in direct[popup], "Popup rows no longer capture their parent")
    live = {n for n in replay if any(s["mode"] == "visit" for s in sites[n])}
    visitors = {}
    for n in sorted(live):
        start = anon + "physicalRenderOperation(" if n.startswith("rustEpubResources(") else n.split("::{lambda")[0]
        visitor = one(start, "::_FUN(void*, PresentationRows&)")
        require("<" + visitor + ">" in blocks[n], f"Missing visitor initializer in {n}")
        visitors[n] = visitor

    transfer = one("<xp_ffi::app::sleep_device::Device as xp_ui::boot::sleep::Host>::transfer")
    present = app + "scene::list::present"
    feed, = find(FEED)
    sources = {present, transfer, "xp_native_sleep_gray_base"}
    entries = replay | sources | {n for n in sites if any(s["mode"] == "sleep" for s in sites[n])}
    # Also extend every selected route already crossing a frozen operation,
    # including native dictionary and option popup routes.
    entries.update(set(sites).intersection(n for row in rows.values() for n in row["chain"]))
    snapshot = one(anon + "PopupPresentation::Snapshot::prepare(")
    entries.add(snapshot)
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

    # Text Settings also submits through XP_EPUB_OPTIONS.rows.submit
    # (RustEpubResources.cpp:1500-1510). It is absent from the old prefixes.
    option = one("ReaderOptionAccess::request(")
    text_path = ("vPortTaskWrapper", "ActivityManager::renderTaskTrampoline(void*)",
                 "ActivityManager::renderTaskLoop()", "xp_app_render", owners.TEXT, owners.TEXT_POPUP)
    require(any(task_chain(r)[:4] == text_path[:4] for r in rows.values()), "Missing render task prefix")
    for a, b in zip(text_path[2:], text_path[3:]):
        require(b in direct[a], f"Missing Text Settings option edge {a} -> {b}")
    bind(owners.TEXT_POPUP, option, "option_popup/text_settings.rs:21")
    paths[option].append(("render", (*text_path, option)))

    if joined:
        # settings/section.rs:303-305 reuses the text popup submission
        # but lends a different receipt (section/paint.rs:26-49).
        section = one("<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::render")
        section_path = (*text_path[:4], section, owners.SECTION, owners.TEXT_POPUP)
        for a, b in zip(section_path[3:], section_path[4:]):
            require(b in callers[a], f"Missing Settings option edge {a} -> {b}")
        paths[option].append(("render", (*section_path, option)))

    # Join the checked display HAL chain at refresh. The gray base can also fall
    # back to displayBuffer. Retain both X3 controllers and all caller frames.
    upload = "xp_display_execute_source"
    refresh = next(r["chain"] for r in rows.values() if upload in r["chain"])
    start = next(i for i, n in enumerate(refresh) if n.startswith("rustAppResources("))
    refresh = refresh[start:refresh.index(upload)+1]
    to = longest_direct(direct, size)
    display = to(upload, feed)[1:]
    if not native:
        bind(present, refresh[0], "list.rs:382" if joined else "list.rs:378")
        bind(transfer, refresh[0], "sleep_device.rs:223")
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
        for n in sorted(sources):
            tail = max((gray_refresh, gray_direct), key=size) if n == gray else refresh
            for task, path in paths[n]:
                # startup.rs:78-94,120-133. Only synchronous splash entry
                # installs the list feed. Crash rendering shares present().
                if n != present or task == "loop":
                    paths.setdefault(feed, []).append((task, (*path, *tail, *display)))

        # Follow the already checked upload prefixes as well. A future route
        # may reach the display without going through either of today's installers.
        for task, path in prefixes(rows, direct, {upload})[upload]:
            paths[feed].append((task, path + display))

        # The popup can read the captured parent again during upload. The
        # capture and preparation frames have returned by the time it does so.
        show = one("presentTransientPopup(")
        popup_refresh = one(anon + "refreshPopup(")
        list_feed = one("ListBandPresentation::feed(")
        paint_rows = one("ListBandPresentation::paintRows(")
        underlay = one(snapshot, "::_FUN(void*, XpGlyphTarget const&)")
        bind(show, popup_refresh, "PopupPresentation.cpp:208")
        bind(feed, list_feed, "display.rs:")
        bind(paint_rows, underlay, "ListBandPresentation.cpp:557")
        require(refresh[1] in direct[popup_refresh] and paint_rows in direct[list_feed], "Popup upload changed")
        for task, path in paths[capture]:
            if path[-2] == show:
                paths.setdefault(underlay, []).append((task, (*path[:-1], popup_refresh, *refresh[1:], *display,
                                                             list_feed, paint_rows, underlay)))
        for task, path in paths[snapshot]:
            scratch = one("DetachedRows::redrawScratch(")
            require(scratch in direct[snapshot], "Missing popup scratch")
            paths.setdefault(scratch, []).append((task, (*path, scratch)))

    if joined:
        # A repeatable popup propagates the release to the parent, then
        # rebuilds it on the next sleep prepare. Neither the original
        # capture nor the pixel-release frame remains on that stack.
        release = one(popup, "#4}::_FUN(void*)")
        band = one(anon + "PopupPresentation::Snapshot::band(")
        prepared = one("ListBandPresentation::preparedBand(")
        require(prepared in direct[band] and paint_rows in direct[prepared], "Missing snapshot raster")
        reset = one("DetachedRows::reset(")
        destroy = one(popup, "#1}::_FUN(void*)")
        popup_ops = {
            "prepare": (snapshot,),
            "releasePixels": (release,),
            "release": to(destroy, reset),
            "band": (band, prepared, paint_rows, underlay),
        }
        for n, group in sites.items():
            for site in group:
                if site["mode"] == "sleep" and site["kind"] in popup_ops:
                    tail = popup_ops[site["kind"]]
                    proof.append(dict(caller=n, target=tail[0], source=site["source"][0], pcs=[site["pc"]]))
                    for task, path in paths[n]:
                        paths.setdefault(tail[-1], []).append((task, path + tail))
        # Retain the option raster adapter in the unfiltered inventory.
        dialog = one(anon + "DialogRows::prepare(")
        dialog_band = one(dialog, "::_FUN(void*, XpGlyphTarget const&)")
        bind(paint_rows, dialog_band, "ListBandPresentation.cpp:557")
        option_band = one("OptionPopup::wrapRows(", "::_FUN(void*, int, int)")
        require(paint_rows in direct[option_band], "Missing option raster")
        serial, = [n for n in replay if n.startswith("SerialScreenshotState writeSerialScreenshot")]
        for n in sorted({serial} | {n for n in find("band") if any(s["mode"] == "sleep" for s in sites[n])}):
            for task, path in paths[n]:
                paths.setdefault(dialog_band, []).append((task, (*path, option_band, paint_rows, dialog_band)))
                if n == serial:
                    paths.setdefault(underlay, []).append((task, path + popup_ops["band"]))
                    paths.setdefault(reset, []).append((task, path + popup_ops["release"]))
        cleanup_path = to(show, reset)[1:]
        first_band = to(show, paint_rows)[1:]
        for task, path in paths[capture]:
            if path[-2] == show:
                paths.setdefault(reset, []).append((task, path[:-1] + cleanup_path))
                paths.setdefault(underlay, []).append((task, (*path[:-1], *first_band, underlay)))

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
    bind("xp_ui_plan_scene", record, "ui_plan.rs:1573" if joined else "ui_plan.rs:1556")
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
        if joined:
            settings = one("prepareSettingsBands(")
            painted = one("RustActivityAdapter::deliverPaintedList(")
            require(painted in direct[settings], "Missing painted list delivery")
            arms.update(RecordedList={settings}, Menu={one("deliverMenu(")},
                        Update={one("deliverUpdateBands(")}, Keyboard={one(anon + "freezeKeyboard(")})
            freeze.update(RecordedList=one(anon + "freezePaintedRow("), Menu=one(anon + "MenuRows::freeze("),
                          Update=one("deliverUpdateBands(", "::_FUN(void*, ListBandPresentation&, XpUiCommand const&, XpUiRect)"),
                          Keyboard=one(anon + "SimpleBands::freeze("))
        for choices in arms.values():
            require(choices <= direct[prepare], f"Missing replay arm {choices - direct[prepare]}")
        require(simple in direct[startup], "Missing startup delivery")
        bind("xp_ui_plan_scene", splash_text.RECORD, "ui_plan.rs:1556")
    for callback in freeze.values():
        bind(record, callback, "ListBandPresentation.cpp:")
    terminal = shared_terminals(data, physical, frames, size)

    splash_edges = {}
    if not native:
        def descend(n):
            return continuations(n, direct.__getitem__, terminal, size, set())[None]

        paint_paths = splash_text.paint_paths(direct, blocks, traces, terminal, descend)
        splash_edges[splash_text.RECORD, splash_text.DRAW], splash_proof = splash_text.choose(paint_paths, size, blocks)
        proof.append(dict(caller=splash_text.FACE, target=splash_text.GLYPH, source="textm/native.rs:702",
                          pcs=[pc for pc, _, _ in traces[splash_text.FACE]]))

    screenshot = app + "screenshot::"
    visit = screenshot + "visit"
    encode = screenshot + "encode"
    flash = screenshot + "flash"
    file = one("ScreenshotUtil::withFile(")
    feedback = one("ScreenshotUtil::withFeedback(")
    raster = one("ResidentImageFrame::raster(")
    paint = one("ListBandPresentation::deliver(", "::_FUN(void*, unsigned char*, int, int)")
    popup_action = one("ListBandPresentation::deliver(", "::_FUN(void*, PopupRequest const&)")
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
        edge("Keyboard", "xp_ui_plan_scene", validate, "ui_plan.rs:1556")
        edge("Keyboard", validate, valid, "ListBandPresentation.cpp:479")
        edge("Keyboard", valid, rebuild + "::valid", "SimpleScreenPresentation.cpp:350")
        edge("Keyboard", rebuild + "::valid", one(resources, ">::valid"), "replay.rs:208")
        leaf = one("freezeListLeaf(")
        for group, start in (("RecordedList", anon + "describePaintedRow("),
                             ("Menu", anon + "MenuRows::describe("), ("Update", "UpdateCanvas::describe(")):
            edge(group, one("captureListOperands("), one(start), "SleepListSource.cpp:111")
            if group != "RecordedList":
                edge(group, leaf, one(start, "SleepListLeaf const&)"), "SleepListSource.cpp:188")
        edge("RecordedList", leaf, one("freezeStatusPreview("), "SleepListSource.cpp:188")
        remap = anon + "describeRemapCaption("
        edge("RecordedList", leaf, one(remap, "SleepListLeaf const&)"), "SleepListSource.cpp:188")
        caption = one(remap, "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")
        edge("RecordedList", stamp, caption, "ListBandPresentation.cpp:133")
        for method in ("drawSubHeader", "drawHelpText"):
            edge("RecordedList", caption, one("BaseTheme::" + method + "("), "RustActivityAdapter.cpp:")
        header = one("ListBandPresentation::screenHeader(")

    callback(visit, file, "screenshot.rs:53")
    callback(visit, feedback, "screenshot.rs:60")
    callback(file, encode, "ScreenshotUtil.cpp:")
    callback(encode, one("ScreenshotUtil::chunk("), "screenshot.rs:100")
    callback(feedback, flash, "ScreenshotBands.cpp:")
    callback(flash, one("ScreenshotUtil::restore("), "screenshot.rs:115")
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
    callback(flash, refresh[0], "screenshot.rs:113")
    resident = one("ResidentImageFrame::feed(")
    bind(feed, resident, "display.rs:")
    cleanup = one("HalDisplay::cleanupGrayscaleBuffers(")
    cleanup_native = one("freeink::FreeInkDisplay::cleanupGrayscaleBuffers(")
    cleanup_driver = one("freeink::RustPanelDriver::cleanupGrayscaleBuffers(")
    bind(cleanup_native, cleanup_driver, "FreeInkDisplay.cpp:")
    require(cleanup_native in direct[cleanup] and refresh[-2] in direct[cleanup_driver], "Changed cleanup")
    resident_paths = [(*refresh, *display, resident), (cleanup, cleanup_native, cleanup_driver, *refresh[-2:], *display, resident)]
    resident_edges = {a: b for path in resident_paths for a, b in zip(path, path[1:])}
    for visitor in visitors.values():
        bind(list_delivery, visitor, "ListBandPresentation.cpp:424")
        bind(rows_delivery, visitor, "PresentationSource.h:123")
        if visitor.startswith("ScreenshotUtil::"):
            callback(visitor, visit, "ScreenshotUtil.cpp:")
        if visitor.startswith(("ReaderOptionAccess::", anon + "drawSourcePopup(")):
            callback(visitor, popup_action, ".cpp:")

    adapter = one("PresentationSource::deliver(", "::_FUN(void*, unsigned char*, int, int)")

    @cache
    def behind(slot, visitor, repeat=False, ready=False):
        if slot is None:
            group, root = "Popup", visitor
        else:
            group = slot.split(".")[0]
            root = next(values[slot] for values in slots.values() if slot in values)

        # On the joined image only KEYBOARD installs a Rust prepare.
        recorder = "Keyboard" if joined and group == "Sleep" else group

        def outgoing(n):
            if ready and n == "xp_keyboard_prepare":
                return set()
            if joined and n == settings and group == "RecordedList":
                return {painted}

            if n == root and group == "Sleep" and slot in slots[REPLAY] and not visitor:
                return set()  # sleep_device/rows.rs:139-142 rejects detached capture.
            if n in resident_edges:
                return {resident_edges[n]}
            if not native and n == prepare:
                if group == "Message" and not repeat:
                    return {simple}  # Repeat capture requires an output, never a visitor.
                return arms.get(recorder, direct[n])
            if not native and n == startup:
                return {simple}
            if n == "xp_ui_plan_scene":
                # A replay recorder does not install the EPUB status painter.
                if group == "Splash" and not native:
                    return {splash_text.RECORD}
                return {record} | joined_edges[recorder][n]
            if n == record:
                if group in ("RecordedList", "Menu", "Update", "Message") and repeat:
                    return {freeze[group], freeze["Qr"]}  # Shared SleepList::freeze for an owned label.
                return {freeze[recorder]} if recorder in freeze else set(freeze.values())

            if group == "Message" and n.startswith("freezeListLeaf("):
                return {one("ListBandPresentation::text(")}  # SimpleScreenPresentation.cpp:492-495.
            children = direct[n] | handlers[n] | joined_edges[recorder][n]
            if joined and group in ("RecordedList", "Menu", "Update") and not repeat:
                children.discard(capture_list)
                if group == "RecordedList" and n == leaf:
                    # RustActivityAdapter.cpp:325-333 handles the header
                    # before the generic leaf. A repeat copy uses both.
                    children.discard(header)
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
            list_visitor = group != "Qr" and not (native and group == "Splash")
            if n == list_delivery and visitor and list_visitor:
                # A live visit defers restore until the visitor asks for pixels.
                children.discard("ListBandPresentation::restorePopups()")
                children.discard(one("ListBandPresentation::releaseDetachedRows("))
            # Only native list rows supply the popup action. The Rust rows
            # and PresentationSource::deliver both publish null in that slot.
            if group in ("Qr", "Splash", "Sleep", "Popup", "Keyboard"):
                children.discard(popup_action)
            if n == raster and visitor:
                if visitor.startswith("ScreenshotUtil::"):
                    children.add(one(anon + "Feedback::paint("))
                else:
                    children.add(one(visitor.split("::{lambda")[0], "::_FUN(void*, XpGlyphTarget const&, unsigned char)"))
            if visitor and ((n == list_delivery and list_visitor) or n == rows_delivery or any(
                    funcs[0].startswith((app + "scene::list::deliver", app + "sleep_device::rows::replay::"))
                    for _, funcs, _ in traces[n])):
                children.add(visitor)
            # A new Rust owner can also call the visitor directly.
            if slot and not native and visitor and n == root and (group not in arms or group == "Keyboard"):
                if group == "Keyboard":
                    bind(n, visitor, "keyboard/replay.rs:129")
                if traces[n]:
                    children.add(visitor)
            for site in sites.get(n, ()):
                kind = site["kind"]
                if kind == PAINT and group == "Keyboard":
                    children.add("xp_keyboard_paint")
                elif kind == PAINT and group in LIST_DELIVERY:
                    children.add(paint)
                elif kind == PAINT and (group in ("Qr", "Popup") or native and group == "Splash"):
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
                    if joined and group in LIST_DELIVERY | {"Qr", "Splash"}:
                        # None of these frames owns a keyboard underlay
                        # (SleepListSource.h default, simple and list constructors).
                        targets_here -= owners.KEYBOARD_SLOTS
                    children.update(targets_here)
            return children

        return continuations(root, outgoing, lambda n: None if n in resident_edges else terminal(n),
                             size, symbols if slot else {adapter}, feed, splash_edges if root == "xp_splash_replay" else None)

    # displayedSource() can point to an owned popup. presentationSource()
    # already unwraps it (GfxRenderer.h:262-269).
    overlay = {n: (owned, popup, capture) for n in replay
               if n.startswith(("xp_native_sleep_capture", "ScreenshotUtil::", "SerialScreenshotState ",
                                "rustEpubResources("))}

    if joined:
        # The live popup visitor runs after capture returns. The generic
        # delivery adapter borrows the snapshot and reads its parent band.
        for caller in sorted(live & overlay.keys()):
            visitor = visitors[caller]
            bind(popup, visitor, "PresentationSource.h:123")
            tail, extra = behind(None, visitor)[adapter]
            require(not extra, "Unexpected terminal charge at popup adapter")
            for task, path in paths[caller]:
                paths.setdefault(underlay, []).append(
                    (task, (*path, owned, popup, *tail, *popup_ops["band"])))

    def measured(exclude=None):
        return measure(paths, sites, slots, visitors, overlay, behind, size, exclude)

    raw = measured()
    if native:
        report = raw
        report["native_refs"] = native_refs
    else:
        try:
            owners.check_sources()
            owners.check_message_callers(direct)
        except (ConfigError, OSError) as error:
            # Keep diagnostic output and charge every combination on drift.
            print(f"Replay exclusions disabled: {error}", file=sys.stderr)
            report = dict(raw, exclusions_disabled=str(error))
        else:
            report = measured(owners.exclusion)
        raw["splash_text"] = report["splash_text"] = splash_proof
    if joined:
        report["joined_refs"] = receipts
    maxima = report["maxima"]
    missing = symbols - {key.split("/")[1] for key in maxima} - set(slots.get(PLANE, {}).values())
    require(not missing, f"Unreached rustslots {missing}")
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
