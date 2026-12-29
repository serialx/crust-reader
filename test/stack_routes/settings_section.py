"""Resolve the Settings session, its borrowed list and its two theme writer paths."""

import json
import re
import struct

EDITOR = "<xp_ffi::app::settings::section::Editor"
CLOCK = "<xp_ffi::app::settings::section::clock::Clock"
SHOW = "xp_ffi::app::scene::list::publication::prepare"  # Installs the Rust list.
ROWS = "<xp_ffi::app::settings::painted::Frame>::layout_rows"
VIEW = "xp_ui::settings::view::prepare"
WRAP = "<xp_ffi::app::abi::Resources>::wrapped_height"


CONTENT = "<xp_ui::settings::view::Content as xp_ui::list::Rows>::height"
HEIGHT = "<xp_ffi::app::scene::list_host::Rows as xp_ui::settings::view::Resources>::height"
HOST = "<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::height"
UPDATE = "<xp_ffi::app::updates::Screen>::build"
KO = "<xp_ffi::app::ko_settings::Editor>::build"


def height_binding(blocks, rows, read, target):
    """Inspect the Resources vtable selected by each owner and its height slot in Content."""
    candidates = {}
    for line in blocks[rows].splitlines():
        found = re.search(r"\baddi\s+\w+,\w+,-?\d+ # (3c\w+) ", line)
        if found:
            address = int(found[1], 16)
            if read(address + 24) == target:
                candidates[address] = line.strip()
    assert len(candidates) == 1, (rows, candidates, HEIGHT)
    address, = candidates
    # Drop, size and alignment precede window, row, width, height and line.
    calls = []
    for load in re.finditer(r"^.*\blw\s+(\w+),24\((?!sp\))\w+\)$", blocks[CONTENT], re.M):
        register = load[1]
        for line in blocks[CONTENT][load.end():].splitlines()[1:12]:
            if re.search(r"\bjalr\s+" + register + "$", line):
                calls.append((load[0].strip(), line.strip(), register))
                break
            if re.search(r"\b(?:j|jal|jalr|jr|ret)\b|(?:^|\s)\w+\s+" + register + ",", line):
                break
    assert calls, (CONTENT, "missing Resources::height load and call")
    return candidates[address], f"{rows}: {address:#x} + 24 = {target:#x}", calls


def qualify(im, work, routes, names, linked, record):
    def read(file):
        return json.loads((work / file).read_text())

    # current.qualify has already checked the drop slot and its create-site load.
    table = int(read("rebind-proof.json")["section teardown"]["vtable"], 16)

    def dispatch(path, method, owner=EDITOR, address=table):
        words = struct.unpack("<12I", im.bytes_at(address, 48))
        name = owner + " as xp_ffi::app::Session>::" + method
        offset, = [4 * i for i, word in enumerate(words) if im.address.get(word) == name]
        binding = im.lines(path[-1], rf"lw\s+\w+,{offset}\(\w+\)")
        binding.append(f"Settings Session {address:#x} + {offset} = {name}")
        im.indirect(path[-1], name, r"\w+", binding)
        return path + [name]

    render = names(routes["native-settingsui-build"])
    prefix = dispatch(render[:render.index("xp_app_render") + 1], "render")
    build = EDITOR + ">::build"
    prepare = "<xp_ffi::app::settings::painted::Frame>::prepare"
    prefix += linked(prefix[-1], EDITOR + ">::render_section", build, prepare)[1:]
    record("settings-section/prepare", "render", prefix + [im.edge(prepare, SHOW)])
    layout = names(routes["native-settingsui-measure-sd-open"])
    rows = ROWS if ROWS in im.frame else prepare
    if rows != prepare:
        prefix.append(im.edge(prepare, rows))
    prefix += [im.edge(rows, VIEW)] + layout[layout.index(VIEW) + 1:layout.index(CONTENT) + 1]
    target, = [pc for pc, name in im.address.items() if name == HEIGHT]
    init, slot, calls = height_binding(im.blocks, rows, lambda pc: struct.unpack("<I", im.bytes_at(pc, 4))[0], target)
    for load, call, register in calls:
        im.indirect(CONTENT, HEIGHT, register, [init, slot, load, call])
    prefix += linked(HEIGHT, HOST, WRAP)
    # Bind the Clock session from its own construction site. All three
    # children share the painted-list measurement and preparation tails.
    create = "xp_ffi::app::settings::section::clock::create"
    addresses = re.findall(r"addi\s+\w+,\w+,-?\d+ # (3c\w+) ", im.blocks[create])
    clock_table, = [int(a, 16) for a in addresses if any(
        im.address.get(word) == CLOCK + " as xp_ffi::app::Session>::render"
        for word in struct.unpack("<12I", im.bytes_at(int(a, 16), 48)))]
    clock = dispatch(render[:render.index("xp_app_render") + 1], "render", CLOCK, clock_table)
    clock += linked(clock[-1], CLOCK + ">::draw", CLOCK + ">::build", prepare)[1:]
    record("settings-clock/prepare", "render", clock + [im.edge(prepare, SHOW)])
    clock += prefix[prefix.index(prepare) + 1:]
    for suffix in ("open", "read", "error", "error--guarded-emit"):
        path = names(routes["owned-menu-measure-sd-" + suffix])
        record("settings-section/measure-sd-" + suffix, "render", prefix + path[path.index(WRAP) + 1:])
        record("settings-clock/measure-sd-" + suffix, "render", clock + path[path.index(WRAP) + 1:])

    # The widget invokes the choice synchronously from touch or handleButtons.
    popup = names(routes["o5a-popup-choice-callback"])
    poll = EDITOR + ">::poll"
    activation = dispatch(popup[:popup.index("<xp_ffi::app::App>::activity_loop") + 1], "input")
    activation.append(im.edge(activation[-1], poll))
    activate = EDITOR + ">::activate"
    commit = im.one("<crust_settings::section::Visit>::commit::")
    immediate = activation + linked(poll, activate, commit)[1:]
    slot, = [s for s in read("linked-epub-leaves.json")["leaves"] if s["field"] == "popup_input"]
    source = slot["function"]
    adapter = "<xp_ffi::app::epub::abi::XpEpubLeaves>::popup_input"
    im.edge(poll, adapter)
    im.indirect(adapter, source, r"\w+", im.lines(poll, rf"lw\s+\w+,{slot['index'] * 4}\(\w+\)"))
    confirm = "OptionPopup::confirmSelection()"
    buttons = im.one("OptionPopup::handleButtons(")
    if im.gh_release:
        # Slot 44 contains the body of handleInput, including the direct
        # touch call to confirm and the separate handleButtons path.
        assert slot["index"] == 44 and im.frame[source] == 96
        handle = source
    else:
        handle = im.one("OptionPopup::handleInput(")
    invoke = popup[popup.index(confirm) + 1]
    choice = EDITOR + ">::show::choose"
    im.indirect(invoke, choice, r"\w+", im.initializer(activate, choice))
    via = [] if im.gh_release else [handle]
    chosen = activation + [adapter] + linked(source, *via, buttons, confirm) + [invoke]
    chosen += linked(choice, EDITOR + ">::choose", commit)
    assert im.edge(handle, confirm) and popup[popup.index(source) + 1] == (buttons if im.gh_release else handle)
    rebuild = im.one("<xp_ffi::app::settings::section::edits::Store as crust_settings::section::Edits>::rebuild")
    reserve = im.one("<alloc::raw_vec::RawVecInner>::try_reserve_exact")
    for name, path in (("immediate", immediate), ("popup", chosen)):
        record("settings-section/rebuild-" + name, "loop", path + linked(commit, rebuild, reserve)[1:])
    return prefix, [immediate, chosen]

def rebind(chain, label, one, bind, blocks):
    """Follow the former menu paths through the shared section session.

    qualify verifies the two Session slots and the height slot in this ELF.
    The remaining recording suffix is shared with the other Rust lists.
    """
    name = label.removeprefix("native-settingsui-")
    session = EDITOR + " as xp_ffi::app::Session>::"
    editor = EDITOR + ">::"
    nav = "<crust_app::settings_widgets::navigation::Navigation>::"
    request = "xp_ffi::app::request_update"
    source = "rust/crates/xp-ffi/src/app/settings/section.rs: Editor Session"
    if name in ("admission", "failed-back", "retry-request"):
        root = "<xp_ffi::app::App>::activity_loop"
        bind(root, session + "input", source)
        tail = {"admission": nav + "input", "failed-back": editor + "back", "retry-request": request}
        chain[chain.index(root)+1:] = [session + "input", editor + "poll", tail[name]]
        return
    first = chain.index("xp_app_render") + 1
    bind("xp_app_render", session + "render", source)
    render = [session + "render", editor + "render_section"]
    build = render + [editor + "build"]
    prepare = "<xp_ffi::app::settings::painted::Frame>::prepare"
    frame = build + [prepare]
    if name == "reject":
        chain[first:] = render + [nav + "reject"]
    elif name in ("publish", "current-revision"):
        # Navigation::publish performs both the revision check and publication.
        chain[first:] = build + [editor + "publish", nav + "publish"]
    elif name == "stale-repaint":
        chain[first:] = build + [editor + "publish", request]
    elif name == "allocation":
        layout = "xp_ffi::app::settings::sample_layout"
        chain[first:chain.index("UITheme::getStatusBarHeight()")] = frame + [layout, "xp_settings_shell_metrics"]
    elif name == "build" or name.startswith("measure-sd-"):
        chain[first:chain.index(VIEW)] = frame + ([ROWS] if ROWS in blocks else [])
        if name == "build":
            return
        fit = "<xp_ffi::app::text_fit::Fit>::"
        chain[chain.index(CONTENT)+1:chain.index("xp_native_width")] = [
            HEIGHT, HOST, WRAP, fit + "next_line", fit + "fits", fit + "measure",
            "<xp_ffi::app::abi::Resources>::text_width"]
    else:
        return first, frame + [SHOW]


ROOT_OLD = "<xp_ui::settings::root::Root<xp_ffi::app::settings::NativeHost>>::"
ROOT = "<xp_ffi::app::settings::Settings as crust_app::settings_widgets::root::Root>::"
RENDER = "xp_ffi::app::settings::render"


def root_visits(routes, edges, edge, proof):
    """Follow the two disjoint command loans from the same render entry."""
    def moved(name):
        name = name.replace("<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::paint::paint::<",
                            "<xp_ffi::app::scene::painter::Binding>::new::paint::<")
        name = name.replace("<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::paint::valid::<",
                            "<xp_ffi::app::scene::painter::Binding>::new::valid::<")
        return name.replace(ROOT_OLD, ROOT).replace(
            "xp_ui::settings::root::rows::Rows<", "crust_app::settings_widgets::root::rows::Rows<")

    # Preparation and presentation can both reject. The preparation path
    # includes one more frame. Require both instructions and charge the longer.
    log = "<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::log"
    prepare = ROOT + "prepare_admitted"
    proof["root draw"] = [edge(RENDER, prepare), edge(prepare, log), edge(RENDER, log)]
    for route in routes.values():
        chain = route["segments"]
        if ROOT_OLD + "render" in chain:
            i = chain.index(ROOT_OLD + "render")
            assert chain[i-1] == RENDER
            target = chain[i+1]
            if target in (log, ROOT_OLD + "reserve", "xp_ui::settings::view::prepare") or target.startswith("ActivityManager::begin("):
                chain[i] = prepare
            else:
                assert target.startswith(("<xp_ffi::app::settings::NativeHost as ", "rustAppResources(")), target
                del chain[i]  # present inlined into the adapter
        chain[:] = [moved(name) for name in chain]
    for item in edges:
        if item["caller"] == ROOT_OLD + "render":
            item["caller"] = prepare if item["callee"].startswith("ActivityManager::begin(") else RENDER
        for key in ("caller", "callee"):
            item[key] = moved(item[key])


def painter_binding(blocks):
    """The synchronous Rust painter fills the last two words of one Paint table."""
    rows = "::<crust_app::settings_widgets::root::rows::Rows<xp_ffi::app::settings::NativeHost>>"
    owner = "<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::paint" + rows
    raster = "<xp_ui::ffi::Raster as xp_ui::draw::Sink>::"
    origins = set()
    result = {}
    for operation, sink, slot in (("valid", "resource_valid", 12), ("paint", "paint", 16)):
        callback = "<xp_ffi::app::scene::painter::Binding>::new::" + operation + rows
        assert callback in blocks
        load, = re.finditer(r"^.*\baddi\s+(\w+),.*<" + re.escape(callback) + ">$", blocks[owner], re.M)
        register = load[1]
        for line in blocks[owner][load.end():].splitlines()[1:25]:
            write = re.search(r"\bsw\s+" + register + r",(\d+)\(sp\)$", line)
            if write:
                origins.add(int(write[1]) - slot)
                break
            assert not re.search(r"\s\w+\s+" + register + ",", line), (callback, line)
        else:
            raise AssertionError(callback)
        calls = []
        code = blocks[raster + sink]
        for fetch in re.finditer(r"^.*\blw\s+(\w+)," + str(slot) + r"\((?!sp\))\w+\)$", code, re.M):
            for instruction in code[fetch.end():].splitlines()[1:26]:
                if re.search(r"\b(?:jalr|jr)\s+" + fetch[1] + "$", instruction):
                    calls.append([fetch[0].strip(), instruction.strip()])
                    break
                if re.search(r"\b(?:jal|jalr|jr|ret|j)\b|\s(?!b(?:eq|ne|lt|ge)|s[whb]\b)\w+\s+" + fetch[1] + ",", instruction):
                    break
        assert calls, (callback, sink)
        result[callback] = [load[0].strip(), line.strip(), calls]
    assert len(origins) == 1 and min(origins) >= 0, origins
    return result
