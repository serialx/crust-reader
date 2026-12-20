"""Resolve the Settings session, its borrowed list and its two theme writer paths."""

import json
import re
import struct

EDITOR = "<xp_ffi::app::settings::section::Editor"
CLOCK = "<xp_ffi::app::settings::section::clock::Clock"
VIEW = "xp_ui::settings::settings_ffi::view"
WRAP = "<xp_ffi::app::abi::Resources>::wrapped_height"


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
    prefix += [im.edge(prepare, VIEW)] + layout[layout.index(VIEW) + 1:layout.index(height) + 1]
    # LLVM may fold this NativeHost thunk into KOReader Settings.
    callback, = [n for n in im.frame if n.startswith("xp_ffi::app::") and n.endswith("::height")
                 and f"<{n}>" in im.blocks[prepare]]
    im.indirect(height, callback, r"\w+", im.initializer(prepare, callback))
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
