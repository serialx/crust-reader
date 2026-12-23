"""Resolve the Settings session, its borrowed list and its two theme writer paths."""

import json
import re
import struct

EDITOR = "<xp_ffi::app::settings::section::Editor"
CLOCK = "<xp_ffi::app::settings::section::clock::Clock"
ROWS = "<xp_ffi::app::settings::painted::Frame>::layout_rows"
VIEW = "xp_ui::settings::settings_ffi::view"
WRAP = "<xp_ffi::app::abi::Resources>::wrapped_height"


PAINTED_HEIGHT = "xp_ffi::app::settings::painted::height"
KO_HEIGHT = "xp_ffi::app::ko_settings::paint::height"


def height_callback(blocks, rows):
    # LLVM can coalesce the two NativeHost adapters. Require the actual
    # initializer in this layout and charge the frame it selects.
    found = [n for n in blocks if n.startswith("xp_ffi::app::") and n.endswith("::height") and f"<{n}>" in blocks[rows]]
    assert len(found) == 1, ("height callback", rows, found)
    callback, = found
    assert callback in (PAINTED_HEIGHT, KO_HEIGHT), callback
    return callback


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
    record("settings-section/prepare", "render", prefix + [im.edge(prepare, "xp_native_simple_band_prepare")])
    # Same list layout as the native rows, then the same Rust wrapper as the
    # owned menu. The Services::height pointer is installed for this call only.
    layout = names(routes["native-settingsui-measure-sd-open"])
    height = im.one("<xp_ui::settings::settings_ffi::Services as xp_ui::settings::view::Resources>::height")
    rows = ROWS if ROWS in im.frame else prepare
    if rows != prepare:
        prefix.append(im.edge(prepare, rows))
    prefix += [im.edge(rows, VIEW)] + layout[layout.index(VIEW) + 1:layout.index(height) + 1]
    callback = height_callback(im.blocks, rows)
    im.indirect(height, callback, r"\w+", im.initializer(rows, callback))
    host = im.one("<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::height")
    # The machine outliner can also move the callback's argument set-up into
    # an OUTLINED_FUNCTION that tail-jumps to the same NativeHost thunk.
    # Count that block's frame too.
    hops = [n for n in im.outgoing(callback) if n.startswith("OUTLINED_FUNCTION_") and host in im.outgoing(n)]
    via = [] if host in im.outgoing(callback) else hops
    assert len(via) <= 1, via
    prefix += linked(callback, *via, host, WRAP)
    # Bind the Clock session from its own construction site. All three
    # children share the painted-list measurement and preparation tails.
    create = "xp_ffi::app::settings::section::clock::create"
    addresses = re.findall(r"addi\s+\w+,\w+,-?\d+ # (3c\w+) ", im.blocks[create])
    clock_table, = [int(a, 16) for a in addresses if any(
        im.address.get(word) == CLOCK + " as xp_ffi::app::Session>::render"
        for word in struct.unpack("<12I", im.bytes_at(int(a, 16), 48)))]
    clock = dispatch(render[:render.index("xp_app_render") + 1], "render", CLOCK, clock_table)
    clock += linked(clock[-1], CLOCK + ">::draw", CLOCK + ">::build", prepare)[1:]
    record("settings-clock/prepare", "render", clock + [im.edge(prepare, "xp_native_simple_band_prepare")])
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
    commit = im.one("<xp_ui::settings::section::Visit>::commit::")
    immediate = activation + linked(poll, activate, commit)[1:]
    slot, = [s for s in read("linked-epub-leaves.json")["leaves"] if s["field"] == "popup_input"]
    source = slot["function"]
    im.indirect(poll, source, r"\w+", im.lines(poll, rf"lw\s+\w+,{slot['index'] * 4}\(\w+\)"))
    confirm = "OptionPopup::confirmSelection()"
    buttons = im.one("OptionPopup::handleButtons(")
    handle = im.one("OptionPopup::handleInput(")
    invoke = popup[popup.index(confirm) + 1]
    choice = EDITOR + ">::show::choose"
    im.indirect(invoke, choice, r"\w+", im.initializer(activate, choice))
    chosen = activation + linked(source, handle, buttons, confirm) + [invoke]
    chosen += linked(choice, EDITOR + ">::choose", commit)
    assert im.edge(handle, confirm) and popup[popup.index(source) + 1] == handle
    rebuild = im.one("<xp_ffi::app::settings::section::edits::Store as xp_ui::settings::section::Edits>::rebuild")
    reserve = im.one("<alloc::raw_vec::RawVecInner>::try_reserve_exact")
    for name, path in (("immediate", immediate), ("popup", chosen)):
        record("settings-section/rebuild-" + name, "loop", path + linked(commit, rebuild, reserve)[1:])
    return prefix, [immediate, chosen]

def rebind(chain, label, one, bind, blocks, capture):
    """Follow the former menu paths through the shared section session.

    qualify verifies the two Session slots and the height thunk in this ELF.
    The remaining recording suffix is shared with the other ListBand users.
    """
    name = label.removeprefix("native-settingsui-")
    session = EDITOR + " as xp_ffi::app::Session>::"
    editor = EDITOR + ">::"
    nav = "<xp_ui::settings::section::Navigation>::"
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
        layout = "<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::layout"
        chain[first:chain.index("UITheme::getStatusBarHeight()")] = frame + [layout, "xp_settings_shell_metrics"]
    elif name == "build" or name.startswith("measure-sd-"):
        chain[first:chain.index("xp_ui::settings::view::prepare")] = frame + [ROWS, VIEW]
        if name == "build":
            return
        height = one("<xp_ui::settings::settings_ffi::Services as xp_ui::settings::view::Resources>::height")
        thunk = height_callback(blocks, ROWS)
        bind(height, thunk, "rust/crates/xp-ffi/src/app/settings/painted.rs:102, Services.height",
             logical_target=PAINTED_HEIGHT)
        host = one("<xp_ffi::app::settings::NativeHost as xp_ui::settings::root::Host>::height")
        via = [] if f"<{host}>" in blocks[thunk] else [
            n for n in blocks if n.startswith("OUTLINED_FUNCTION_") and f"<{n}>" in blocks[thunk]
            and f"<{host}>" in blocks[n]]
        fit = "<xp_ffi::app::text_fit::Fit>::"
        chain[chain.index(height)+1:chain.index("xp_native_width")] = [
            thunk, *via, host, WRAP, fit + "next_line", fit + "fits", fit + "measure",
            "<xp_ffi::app::abi::Resources>::text_width"]
    else:
        painted = one("RustActivityAdapter::preparePaintedList(")
        freeze = one("(anonymous namespace)::freezePaintedRow(")
        assert f"<{freeze}>" in blocks[painted]
        bind(capture[-3], freeze, "src/activities/RustActivityAdapter.cpp: preparePaintedList")
        path = frame + [capture[0], one("prepareSettingsBands("), painted] + capture[2:-2] + [freeze]
        if name != "header":
            path.append(one("freezeListLeaf("))
        return first, path
