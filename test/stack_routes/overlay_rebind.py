"""Verify the physical calls and callback addresses used by overlay and sleep routes."""

import json
import re
import subprocess

import linked
import popup_layer as popups


def aligned_callback_tables(block, callee, stack_args):
    """Match an aligned a3 table followed only by stack arguments and the direct call."""
    # An ADDI with a zero low part prints as mv without an address annotation.
    lines = block.splitlines()
    for i, line in enumerate(lines):
        high = re.fullmatch(r"\s*([0-9a-f]+):\s+([0-9a-f]{5})6b7\s+lui\s+a3,0x([0-9a-f]+)", line)
        call = i + 2 + len(stack_args)
        if not high or call >= len(lines):
            continue
        if not re.fullmatch(r"\s*[0-9a-f]+:\s+00068693\s+mv\s+a3,a3", lines[i + 1]):
            continue
        assert int(high[2], 16) == int(high[3], 16)
        assert int(lines[i + 1].split(":")[0], 16) == int(high[1], 16) + 4
        args = lines[i + 2:call]
        if not all(re.search(rf"\baddi\s+a{n},sp,\d+$", arg) for n, arg in zip(stack_args, args)):
            continue
        # A long direct call adds one auipc before the annotated jalr.
        target = r"[0-9a-f]+ <" + re.escape(callee) + r">$"
        if re.search(r"\bjal\s+" + target, lines[call]) or (
            call + 1 < len(lines)
            and re.search(r"\bauipc\s+ra,0x[0-9a-f]+$", lines[call])
            and re.search(r"\bjalr\s+(?:-?\d+\(ra\)|ra) # " + target, lines[call + 1])
        ):
            yield int(high[2], 16) << 12


def png_callback_address(block):
    """Resolve the fourth argument of decode_rows, including an aligned callback table."""
    tables = {
        int(addr, 16)
        for addr in re.findall(
            r"addi\s+a3,a3,-?\d+ # ([0-9a-f]+)[^\n]*\n(?:[^\n]*\n){0,6}[^\n]*<xp_ffi::png::decode_rows>",
            block,
        )
    }
    tables.update(aligned_callback_tables(block, "xp_ffi::png::decode_rows", range(3)))
    assert len(tables) == 1, tables
    return tables.pop()


def overlay_callback_address(block, callee):
    annotated = re.findall(
        r"addi\s+a3,a3,-?\d+ # ([0-9a-f]+)[^\n]*\n(?:[^\n]*\n){0,7}[^\n]*<" + re.escape(callee) + r">",
        block,
    )
    tables = [int(addr, 16) for addr in annotated]
    tables.extend(aligned_callback_tables(block, callee, (2,)))
    assert len(tables) == 1, tables
    return tables[0]


def saved_toolbar_dispatch(body):
    """Follow the toolbar's spilled a6 through a callee-saved register across menu setup."""
    ops = dict(re.findall(r"^([0-9a-f]+):\s+[0-9a-f]+\s+([^\n]+)", body, re.M))
    move = re.search(r"mv\s+(s[67]),a6\b", body[:2200])
    assert move
    source = move[1]
    spill = re.search(rf"sw\s+{source},(\d+)\(sp\)", body)
    assert spill and move.end() < spill.start()
    assert not re.search(rf"\s\S+\s+{source},", body[move.end():spill.start()])
    store = spill[1]
    assert re.findall(r"sw\s+(\w+)," + store + r"\(sp\)", body) == [source]
    # At the call, the last write on every incoming path must load the same spill.
    pred = {pc: set() for pc in ops}
    prev = None
    for pc, op in ops.items():
        if prev:
            pred[pc].add(prev)
        if re.match(r"(?:b\w+|j)\s", op):
            dest = re.search(r"([0-9a-f]+) <", op)
            assert dest
            pred[dest[1]].add(pc)
        assert not re.match(r"jr\s", op)
        prev = None if re.match(r"(?:j|ret)\b", op) else pc
    ((call, saved),) = [(pc, match[1]) for pc, op in ops.items()
                        if (match := re.fullmatch(r"jalr\s+(s[45])", op))]
    pending, seen, loads = {call}, set(), set()
    while pending:
        pc = pending.pop()
        seen.add(pc)
        if re.match(rf"\S+\s+{saved},", ops[pc]):
            assert re.fullmatch(rf"lw\s+{saved}," + store + r"\(sp\)", ops[pc]), ops[pc]
            loads.add(pc)
        else:
            assert pred[pc]
            pending.update(pred[pc] - seen)
    assert loads
    return f"mv {source},a6, sw {source},{store}(sp), lw {saved},{store}(sp) at {sorted(loads)}, jalr {saved} at {call}"


def inline_binding(bind, stream):
    """Prove the stream value jumps past the null case to the owner/stream stores."""
    line = r"([0-9a-f]+):\s+[0-9a-f]+\s+"
    instructions = re.findall(line + r"([^\n]+)", bind)
    for i, (_, op) in enumerate(instructions):
        value = re.fullmatch(r"addi\s+(\w+),\1,-?\d+ # \w+ <" + re.escape(stream) + ">", op)
        if not value:
            continue
        assert i and value[1] != "a0"
        assert re.fullmatch(rf"lui\s+{value[1]},0x[0-9a-f]+", instructions[i-1][1])
        jump = re.match(r"j\s+([0-9a-f]+) <", instructions[i+1][1])
        assert jump
        start = next(j for j, (pc, _) in enumerate(instructions) if pc == jump[1])
        assert start == i + 3 and re.fullmatch(rf"li\s+{value[1]},0", instructions[i+2][1])
        high, low, owner, callback = [op for _, op in instructions[start:start+4]]
        base = re.fullmatch(r"lui\s+(\w+),0x[0-9a-f]+", high)
        assert base and base[1] not in ("a0", value[1])
        reg = base[1]
        address = re.match(rf"addi\s+{reg},{reg},-?\d+ # (\w+) <", low)
        first = re.fullmatch(rf"sw\s+a0,(\d+)\({reg}\)", owner)
        second = re.fullmatch(rf"sw\s+{value[1]},(\d+)\({reg}\)", callback)
        assert address and first and second and int(second[1]) == int(first[1]) + 4
        return address[1], second[1], bind
    raise AssertionError("no linked stream assignment")


def sd_callbacks(dwarf, sites, prepare, fetch):
    """Require each scoped cache operation at a linked indirect call in prepare."""
    methods = {
        "<xp_core::sdfont::pool::File>::open": "open",
        "<xp_core::sdfont::pool::File>::read_sequential::<xp_core::font::raw::Glyph>": "read",
        "<xp_core::sdfont::pool::Services>::log": "diagnostic",
    }
    found = {}
    for pc, body in re.findall(r"^0x([0-9a-f]+)\n([\s\S]*?)(?=^0x|\Z)", dwarf, re.M):
        frames = body.splitlines()[::2]
        if pc in sites and frames[0] in methods and frames[1:2] == [fetch] and frames[-1] == prepare:
            found["xp_ffi::font_sd::" + methods[frames[0]]] = f" Inlined at jalr {pc}: {body}"
    assert len(found) == len(methods), found.keys()
    return found


def route_dialog(steps, at, one, blocks):
    """Replace the native dialog painter below one option popup by the Rust one.

    option_popup/layer.rs records the dialog. saved.rs draws the wrapped title and
    headline one line at a time, and the other labels as one text each. The record
    asks the widget for its window, and this refreshes the theme.
    """
    sdk = steps[at]
    if sdk.startswith("refreshSharedUiThemeTokens("):
        start = one("ReaderOptionAccess::start(")
        steps[at:at+1+(steps[at+1] == "refreshSharedUiThemeTokens(short)")] = [popups.DIALOG, popups.DIALOG_SOURCE + "begin", start, popups.theme(start, blocks)]
        return
    wrapped = sdk.startswith("void freeink::ui::layoutText<freeink::ui::optionDialog<17u>")
    assert wrapped or sdk.startswith("void freeink::ui::button<17u>("), sdk
    end = steps.index("xp_native_draw_pixels", at) + 1
    steps[at:end] = [popups.DIALOG, popups.DIALOG_PAINT, *([popups.DIALOG_LINES] if wrapped else []),
                     "xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw",
                     "<xp_ffi::text_run::Run>::paint_styled"]


def rebind_overlays(spec, by_name, blocks, att, attestations, proof, instruction_edge, options):
    # Resolve the actual physical frame and preserve the source-selected native transition binding.
    install = "<xp_ui::app::Application<xp_ffi::app::Owner>>::install::<xp_ffi::app::App>"
    drain = install.replace("::install::", "::drain::")
    if install not in by_name:
        enter = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::enter"
        (call,) = [x for x in by_name[drain]["calls"] if x["name"] == enter]
        inlining = subprocess.check_output(
            [
                options.tool_prefix + "addr2line",
                "-iCf",
                "-e",
                options.elf,
                hex(int(call["pc"], 16) - 4),
                "0x" + call["pc"],
            ],
            text=True,
        )
        assert install in inlining and drain in inlining, inlining
        proof["inlined_install"] = {
            "dwarf": inlining,
            "physical_frame": by_name[drain]["frame"],
            "edges": {},
            "routes": [],
        }
        graph = {name: {edge["name"] for edge in entry["calls"]} for name, entry in by_name.items()}
        frames = {name: {"fixed_frame": entry["frame"]} for name, entry in by_name.items()}
        for name, row in spec["routes"].items():
            steps = row["segments"]
            if install not in steps:
                continue
            i = steps.index(install)
            assert steps[i - 1] == drain
            successor = steps[i + 1]
            e = proof["inlined_install"]["edges"]
            middle = []
            if successor not in graph[drain]:
                middle = linked.helper_path(drain, successor, graph, frames)
            chain = [drain, *middle, successor]
            e[successor] = [instruction_edge(a, b) for a, b in zip(chain, chain[1:])]
            proof["inlined_install"]["routes"].append(name)
            steps[i:i+1] = middle
    old_decoder = (
        "<xp_core::png::Decoder>::decode::<xp_ffi::png::Services, xp_ffi::png::xp_png_render::{closure#0}>"
    )
    decoder = "xp_ffi::png::decode_rows"
    if decoder in by_name:
        import struct

        callback = "xp_ffi::png::render::<xp_ffi::png::Services>::{closure#0}"
        scanline = "<xp_core::image::Pipeline>::row::<xp_ffi::png::Services>"
        gaps = "<xp_core::image::Pipeline>::gaps::<xp_ffi::png::Services>"
        address = png_callback_address(blocks["xp_png_render"])
        if address == int(by_name[callback]["address"], 16):
            load = re.search(r"sw\s+a3,(\d+)\(sp\)", blocks[decoder])
            assert load
            slot = load[1]
            target = address
            via = f"direct callback address {address:x} in a3"
        else:
            elf = options.elf.read_bytes()
            off = struct.unpack_from("<I", elf, 28)[0]
            size, num = struct.unpack_from("<HH", elf, 42)
            offsets = [
                fo + address - va
                for kind, fo, va, _, length, *_ in (
                    struct.unpack_from("<8I", elf, off + i * size) for i in range(num)
                )
                if kind == 1 and va <= address <= va + length - 20
            ]
            (file_offset,) = offsets
            (target,) = struct.unpack_from("<I", elf, file_offset + 16)
            assert target == int(by_name[callback]["address"], 16)
            load = re.search(r"lw\s+(\w+),16\(a3\)\s*\n[^\n]*sw\s+\1,(\d+)\(sp\)", blocks[decoder])
            assert load, blocks[decoder]
            slot = load[2]
            via = f"vtable {address:x} slot +16 = {target:x}"
        call = re.search(r"lw\s+(\w+)," + slot + r"\(sp\)\s*\n[^\n]*jalr\s+\1\b", blocks[decoder])
        assert call
        att["edges"].append(
            dict(
                caller=decoder,
                callee=callback,
                kind="linked scanline callback",
                source="rust/crates/xp-ffi/src/png.rs",
                mechanism=f"xp_png_render supplies {via}. " + load[0] + " " + call[0],
            )
        )
        attestations.write_text(json.dumps(att, indent=2) + "\n")
        pngproof = proof["shared_png_decoder"] = dict(
            binding=via, callback_address=hex(target), load=load[0], dispatch=call[0], paths={}
        )
        for name, route in spec["routes"].items():
            steps = route["segments"]
            if old_decoder not in steps:
                continue
            i = steps.index(old_decoder)
            assert steps[i - 1] == "xp_png_render"
            next_frame = steps[i + 1]
            new = [decoder]
            checked = [instruction_edge("xp_png_render", decoder)]
            if next_frame == gaps:
                new.append(callback)
                if any(x["name"] == gaps for x in by_name[callback]["calls"]):
                    checked.append(instruction_edge(callback, gaps))
                else:
                    new.append(scanline)
                    checked.append(instruction_edge(callback, scanline))
                    checked.append(instruction_edge(scanline, gaps))
            else:
                checked.append(instruction_edge(decoder, next_frame))
            steps[i : i + 1] = new
            pngproof["paths"][name] = checked
    old_overlay = "<xp_ffi::app::epub::EpubSession>::render_overlay"
    new_overlay = old_overlay + "_to"
    if new_overlay in by_name:
        for name, row in spec["routes"].items():
            steps = row["segments"]
            if old_overlay in steps:
                i = steps.index(old_overlay)
                proof.setdefault("reader toolbar buffered painter", {})[name] = [
                    instruction_edge(old_overlay if old_overlay in by_name else steps[i - 1], new_overlay),
                    instruction_edge(new_overlay, steps[i + 1]),
                ]
                steps[i:i+1] = ([old_overlay] if old_overlay in by_name else []) + [new_overlay]
    if new_overlay in by_name:
        old, new = ">::render_overlay::{closure#1}", ">::render_overlay_to::{closure#1}"
        source = "<xp_ffi::app::epub::EpubSession>::with_chapter_title::title"
        seen = set()
        for name, row in spec["routes"].items():
            steps = row["segments"]
            for i, step in enumerate(steps):
                if old not in step:
                    continue
                rebound = step.replace(old, new)
                if rebound not in by_name and step.endswith(">>::call_once"):
                    rebound = new_overlay + "::{closure#1}"
                assert rebound in by_name and step not in by_name, step
                if steps[i - 1] == source:
                    (evidence,) = [
                        line.strip() for line in blocks[new_overlay].splitlines() if "<" + rebound + ">" in line
                    ]
                    assert "a2," in evidence
                    if rebound not in seen:
                        (baseline,) = [b for b in att["edges"] if b["caller"] == source and b["callee"] == step]
                        att["edges"].append(
                            dict(
                                baseline,
                                callee=rebound,
                                mechanism=baseline["mechanism"] + " The current toolbar supplies " + evidence,
                            )
                        )
                        seen.add(rebound)
                    proof.setdefault("reader toolbar scoped title", {})[name] = evidence
                else:
                    proof.setdefault("reader toolbar title callback", {})[name] = instruction_edge(
                        steps[i - 1], rebound
                    )
                steps[i] = rebound
        attestations.write_text(json.dumps(att, indent=2) + "\n")

    # Reader masks no longer dispatch to GfxRendererTarget::bitmap. The
    # former drawPixel log tails now charge the toolbar image recording path.
    draw = "xp_ffi::app::icons::current"
    mask = "xp_ffi::app::icons::mask"
    plan = "<xp_ffi::ui_plan::Plan>::"
    for label, row in spec["routes"].items():
        steps = row["segments"]
        if label == "owned-clippings-bookmark-icon":
            tail = ["xp_ui_plan_shape", plan + "shape", plan + "clip_index"]
        elif label == "mode-bitmap-pixel":
            tail = ["<xp_core::glyph::Surface>::pixel"]
        elif label == "mode-bitmap-sampling":
            tail = ["xp_native_render_target", "GfxRenderer::pageTargetFacts(XpPageTarget&) const",
                    "GfxRenderer::glyphTargetFacts() const"]
        elif label == "owned-toolbar-icon" or label.startswith("mode-bitmap-log-"):
            tail = ["xp_ui_plan_image", plan + "image", plan + "header", plan + "clip_index"]
        else:
            continue
        i, = [i for i, step in enumerate(steps) if step.startswith("rustEpubResources(")
              and "XpUiRect, XpUiRect" in step]
        assert steps[i] not in by_name
        # Sampling borrows the target before the shared mask compositor runs.
        if label != "mode-bitmap-sampling" and mask in by_name:
            tail.insert(0, mask)
        steps[i:] = [draw, *tail]
        proof.setdefault("reader icon composition", {})[label] = [
            instruction_edge(a, b) for a, b in zip(steps[i - 1:], steps[i:])]

    # Bind frozen routes and callback edges to the current input and painter signatures.
    def qualify(step):
        # Home's rebuild no longer takes a single byte. Refresh is now the first such lambda.
        if step == "rustAppResources(GfxRenderer&, MappedInputManager&)::{lambda(unsigned char)#2}::_FUN(unsigned char)":
            current = step.replace("#2", "#1")
            assert step not in by_name and current in by_name
            return current
        if step.startswith(("drawReaderToolbarIcon(", "sampleReaderUtilityLayout(")):
            return step.replace("GfxRenderer&", "GfxRenderer const&")
        if step.startswith("rustEpubResources("):
            return step.replace("void*, XpEpubPopupInput*", "void*, unsigned char, XpEpubPopupInput*")
        if step == "OptionPopup::handleInput(MappedInputManager&, std::function<void ()> const&)":
            return "OptionPopup::handleInput(MappedInputManager const&, std::function<void ()> const&, HomeButtonAction)"
        return step

    # On the resident build Home, Settings, lists and QR freeze their header before the
    # raster callback. Its old buffered branch ends here. Prepared header paths
    # and the remaining native theme callers are audited independently.
    retired = ("rustAppResources(GfxRenderer&, MappedInputManager&)::{lambda(XpUiRect, XpAppText)#",
               "rustEpubResources(GfxRenderer&, MappedInputManager&)::{lambda(XpUiRect, XpAppText, unsigned char)#",
               "drawReaderHeader(", "xp_settings_shell_paint")
    assert not any(name.startswith(retired) for name in by_name)
    att["edges"] = [edge for edge in att["edges"]
                    if not any(edge[key].startswith(retired) for key in ("caller", "callee"))]
    for label, row in spec["routes"].items():
        steps = row["segments"]
        for i, name in enumerate(steps):
            if name.startswith(retired):
                if name == "xp_settings_shell_paint":
                    assert label.startswith("s1-render-header")
                    assert "settings::NativeHost as xp_ui::settings::root::Host>::paint::paint" in steps[i-1]
                else:
                    assert steps[i-1].endswith(">::paint") and "lambda" in name
                proof.setdefault("retired buffered headers", {})[label] = steps[i:]
                del steps[i:]
                break

    # The C3 page owns its title and battery. The buffered definition
    # callback now only borrows a label from the EPUB payload. Bind that
    # smaller loan to the linked table, and require both painters to be gone.
    drawing = "<xp_ffi::app::epub::children::definition_view::Drawing>::draw"
    old, = [e for e in att["edges"] if e["caller"] == drawing
            and "XpDefinitionPayloadStorage const*, XpUiRect, long, long" in e["callee"]]
    original = old["callee"]
    assert original not in by_name
    assert not any(name.startswith(("BaseTheme::drawHeader(", "RoundedRaffTheme::drawHeader(",
                                    "DefinitionPayload::drawHeader(")) for name in by_name)
    leaves = json.loads((attestations.parent / "linked-epub-leaves.json").read_bytes())["leaves"]
    word, = [row for row in leaves if row["field"] == "child_definition_headword"]
    target = word["function"]
    assert "lambda(XpDefinitionPayloadStorage const*)" in target and target in by_name
    att["edges"] = [e for e in att["edges"] if not e["caller"].startswith("DefinitionPayload::drawHeader(")
                    and not e["callee"].startswith("RoundedRaffTheme::drawHeader(")]
    old.clear()
    old.update(caller=drawing, callee=target, kind="linked definition label",
               source="definition_view.rs Drawing::draw, DefinitionPhysical.headword",
               mechanism=f"XpEpubLeaves child_definition_headword at {word['address']}")
    for edge in att["edges"]:
        for key in ("caller", "callee"):
            edge[key] = qualify(edge[key])
    attestations.write_text(json.dumps(att, indent=2) + "\n")
    rebound = {}
    for label, row in spec["routes"].items():
        steps = row["segments"]
        if original in steps:
            i = steps.index(original)
            assert steps[i - 1] == drawing and steps[i + 1].startswith("DefinitionPayload::drawHeader(")
            rebound[label] = steps[i:]
            steps[i:] = [target]
        row["segments"] = [qualify(step) for step in steps]
    assert set(rebound) == {"o4b-definition-header-theme", "d1-render-header", "d1-render-rounded-header"}
    proof["definition label"] = dict(leaf=word, retired=rebound)

    metric = "xp_ffi::app::keyboard::metrics::"
    height = "<xp_ffi::app::abi::Resources>::line_height"

    def keyboard_painter(key):
        if key.startswith("KeyboardEntryActivity::metrics() const::"):
            return metric + ("measure" if "unsigned char const*" in key else "line")
        return (
            key.replace(
                "KeyboardEntryActivity::paintChrome(XpUiCommand const&, XpUiRect, XpAppText)",
                "KeyboardEntryActivity::paintChrome(GfxRenderer&, MappedInputManager const&, XpUiCommand const&, "
                "XpUiRect, XpAppText, XpAppText const*)",
            )
        )

    if metric + "measure" in by_name:
        assert "xp_keyboard_metrics" not in by_name
        for phase in ("input", "render"):
            # Building the table is now inline. Charge the enclosing frame and verify both bindings.
            steps = spec["routes"]["r2-xp_keyboard_metrics-" + phase]["segments"]
            assert steps[-1] == "xp_keyboard_metrics"
            steps.pop()
            proof.setdefault("keyboard metric bind", {})[phase] = [
                instruction_edge(steps[-1], metric + fn) for fn in ("measure", "line")
            ]
        for edge in list(att["edges"]):
            if edge["caller"].startswith("KeyboardEntryActivity::paintChrome(") and edge["callee"].startswith("BaseTheme::drawHeader("):
                att["edges"].remove(edge)
                continue
            changed = {k: keyboard_painter(edge[k]) for k in ("caller", "callee")}
            if not any(changed[k] != edge[k] for k in changed):
                continue
            if changed["callee"].startswith(metric):
                edge.update(**changed, source="rust/crates/xp-ffi/src/app/keyboard.rs:74-111",
                            mechanism="Keyboard layout invokes the Rust Metrics table bound by with_metrics.")
                continue
            att["edges"].append(
                dict(
                    edge,
                    **changed,
                    mechanism=edge["mechanism"]
                    + " Same physical painter with explicit renderer/input operands.",
                )
            )
        attestations.write_text(json.dumps(att, indent=2) + "\n")
        for name, row in spec["routes"].items():
            steps = row["segments"]
            for i, step in enumerate(steps):
                new = keyboard_painter(step)
                if new == step:
                    continue
                if new not in by_name and steps[i-1] == "xp_keyboard_chrome":
                    # The caller may contain the whole painter. Keep the source step
                    # until the linked route verifies its inlined body.
                    steps[i] = new
                    continue
                assert step not in by_name and new in by_name
                if new.startswith(metric):
                    if new == metric + "line":
                        assert steps[i + 1:] == ["GfxRenderer::getLineHeight(int) const"]
                        steps[i + 1] = height
                    # linked.routes follows and charges any outlined tail into the provider.
                    proof["keyboard metric bind"][new] = steps[i + 1]
                else:
                    proof.setdefault("keyboard physical painter", {})[new] = instruction_edge(steps[i - 1], new)
                steps[i] = new
    if new_overlay in by_name:
        from struct import unpack_from

        owner = "<xp_ffi::app::epub::EpubSession>"
        toolbar = "<xp_ffi::app::epub::children::owned::Toolbar>::render"
        closure = owner + "::render_overlay::{closure#0}"
        model = owner + "::paint_overlay_model"
        scene = "xp_ffi::app::scene::paint"
        caller = old_overlay if old_overlay in by_name else owner + "::render"
        address = overlay_callback_address(blocks[caller], new_overlay)
        image = options.elf.read_bytes()
        (phoff,) = unpack_from("<I", image, 28)
        size, count = unpack_from("<HH", image, 42)
        (file_offset,) = (
            offset + address - vaddr
            for kind, offset, vaddr, _, length, *rest in (
                unpack_from("<8I", image, phoff + i * size) for i in range(count)
            )
            if kind == 1 and vaddr <= address <= vaddr + length - 20
        )
        (fnmut,) = unpack_from("<I", image, file_offset + 16)
        assert fnmut == int(by_name[closure]["address"], 16)

        def spill_dispatch(body, arg, arg_out, target):
            aliases = {arg, *re.findall(r"mv\s+(s\d+)," + arg + r"\b", body[:2200])}
            slots = {slot for reg in aliases for slot in re.findall(r"sw\s+" + reg + r",(\d+)\(sp\)", body)}
            (line,) = [
                line
                for slot in slots
                for line in re.findall(
                    r"(lw\s+" + arg_out + "," + slot + r"\(sp\)\n(?:[^\n]*\n){0,2}[^\n]*" + target + ")", body
                )
            ]
            return line

        active = blocks[toolbar]
        moved = re.search(r"mv\s+(s\d+),a6\b", active[:2200])
        painter = "<xp_ffi::app::epub::children::owned::Toolbar>::paint"
        indirect_owner = toolbar
        shown = "xp_ffi::app::epub::children::toolbar_view::show"
        if painter in by_name and f"<{painter}>" in active:
            indirect_owner = painter
            assert moved
            forwarded = re.search(r"mv\s+a7," + moved[1] + r"\n(?:[^\n]*\n){0,4}[^\n]*<" + re.escape(painter) + ">", active)
            assert forwarded
            body = blocks[painter]
            saved = re.search(r"sw\s+a7,(\d+)\(sp\)", body)
            assert saved
            loaded = re.search(r"lw\s+a3," + saved[1] + r"\(sp\)\n", body[saved.end():])
            assert loaded
            after = body[saved.end()+loaded.end():]
            call = re.search(r"jalr\s+a3\s*$", after, re.M)
            assert call and not re.search(r"\s\w+\s+a3,|\s(?:jal|jalr)\s+", after[:call.start()])
            dispatched = " ".join([moved[0], forwarded[0], saved[0], loaded[0], call[0]])
        elif shown in by_name:
            # toolbar_view.rs paints from its own step. The painter stays in a saved register until then.
            indirect_owner = shown
            assert moved
            passed_on = re.search(r"mv\s+a5," + moved[1] + r"\n[^\n]*<" + re.escape(shown) + ">", active)
            assert passed_on
            assert not re.search(r"\s(?!s[whb]\s|b\w+\s)\w+\s+" + moved[1] + ",", active[moved.end():passed_on.start()])
            body = blocks[shown]
            call = re.search(r"jalr\s+a5\s*$", body, re.M)
            assert call and not re.search(r"\s\w+\s+a5,|\s(?:jal|jalr)\s+", body[:call.start()])
            dispatched = " ".join([moved[0], passed_on[0], call[0]])
        elif moved and moved[1] in ("s6", "s7") and re.search(r"jalr\s+s[45]\s*$", active, re.M):
            dispatched = saved_toolbar_dispatch(active)
        elif moved and re.search(r"jalr\s+a4\s*$", active, re.M):
            # The menu operands add setup instructions after the FnMut dispatch pointer was reloaded.
            store = re.search(r"sw\s+" + moved[1] + r",(\d+)\(sp\)", active[moved.end() :])
            assert store
            loaded = re.search(r"lw\s+a4," + store[1] + r"\(sp\)\n", active)
            assert loaded
            until_call = re.search(r"^.*?jalr\s+a4\s*$", active[loaded.end() :], re.M | re.S)
            assert until_call and not re.search(r"\s\w+\s+a4,|\s(?:jal|jalr)\s+(?!a4\b)", until_call[0])
            dispatched = " ".join([moved[0], store[0], loaded[0], until_call[0]])
        else:
            dispatched = spill_dispatch(active, "a6", "a3", r"jalr\s+a3\b")
        passed = spill_dispatch(blocks[model], "a5", "a6", re.escape("<" + toolbar + ">"))
        (reg,) = set(re.findall(r"mv\s+(s\d+),a3\b", blocks[new_overlay][:2300]))
        load = re.search(
            r"lw\s+a5,16\(" + reg + r"\)[^\n]*\n(?:[^\n]*\n){0,12}[^\n]*<" + re.escape(model) + ">",
            blocks[new_overlay],
        )
        assert load
        mechanism = (
            f"Buffered render supplies vtable {address:x}, whose FnMut slot at +16 is {fnmut:x}. "
            + load.group(0)
            + " "
            + passed
            + " "
            + dispatched
        )
        att["edges"].append(
            dict(
                caller=indirect_owner,
                callee=closure,
                kind="linked toolbar FnMut slot",
                source="rust/crates/xp-ffi/src/app/epub/overlay_view.rs",
                mechanism=mechanism,
            )
        )
        attestations.write_text(json.dumps(att, indent=2) + "\n")
        for name, route in spec["routes"].items():
            steps = route["segments"]
            if toolbar in steps and steps[steps.index(toolbar) + 1 : steps.index(toolbar) + 2] == [scene]:
                i = steps.index(toolbar) + 1
                steps[i:i] = [closure] if indirect_owner == toolbar else [indirect_owner, closure]
                via = [c["name"] for c in by_name[closure]["calls"] if c["name"].startswith("OUTLINED_FUNCTION_")]
                if f"<{scene}>" not in blocks[closure]:
                    thunk, = re.findall(r"\b(?:j\s+|jr\s+-?\d+\(t1\) # )[0-9a-f]+ <(OUTLINED_FUNCTION_\d+)>", blocks[closure])
                    via = [thunk]
                proof.setdefault("toolbar scene callback", {})[name] = [
                    instruction_edge(a,b) for a,b in zip([closure,*via],[*via,scene])]
    native = "OptionPopup::render(GfxRenderer const&) const"
    # option_popup/selection.rs, children/publication.rs and
    # option_popup/page.rs. The Rust popup layer draws the options above a list.
    def one(prefix):
        found, = [n for n in by_name if n.startswith(prefix)]
        return found

    process = "OptionPopup::processRender(GfxRenderer&, MappedInputManager const&) const"
    for name, route in spec["routes"].items():
        steps = route["segments"]
        if native not in steps:
            continue
        i = steps.index(native)
        if steps[i-1] == process:
            steps[i-1:i+1] = ["xp_ffi::app::epub::option_popup::selection::present"]
        elif name.startswith("recovery-paint-"):
            # Replace both the retired EPUB callback and the frozen painter.
            steps[i-1:i+1] = ["xp_ffi::app::epub::option_popup::white::present"]
        else:
            steps[i-1:i+1] = ["<xp_ffi::app::epub::EpubSession>::present_list_popup"]
            route_dialog(steps, i, one, blocks)
    footnote = "<xp_ffi::app::epub::children::selection_owned::Footnote>::highlight"
    inst = footnote + "::<true>"
    log = "rustEpubResources(GfxRenderer&, MappedInputManager&)::{lambda(unsigned char, XpAppText, XpAppText)#1}::_FUN(unsigned char, XpAppText, XpAppText)"
    if inst in by_name and footnote not in by_name:
        (reg,) = re.findall(r"mv\s+(s\d+),a1\b", blocks[inst][:1500])
        jumps = re.findall(r"[^\n]*jalr\s+" + reg + r"\n", blocks[inst])
        assert len(jumps) == 2
        jump = " / ".join(jumps)
        parent = "<xp_ffi::app::epub::children::selection_owned::Footnote>::activity_render"
        edge = instruction_edge(parent, inst)
        number = "<xp_ffi::app::epub::children::footnote::Number>::paint"
        paint = "xp_ffi::app::scene::paint"
        for name, route in spec["routes"].items():
            steps = route["segments"]
            if footnote in steps:
                at = steps.index(footnote)
                assert at > 0 and steps[at - 1] == parent
                steps[at] = inst
                if steps[at + 1:at + 2] == [paint] and any(c["name"] == number for c in by_name[inst]["calls"]):
                    proof.setdefault("footnote number", {})[name] = [
                        instruction_edge(inst, number), instruction_edge(number, paint)
                    ]
                    steps.insert(at + 1, number)
        (baseline,) = [a for a in att["edges"] if a["caller"] == footnote and a["callee"] == log]
        att["edges"].append(
            dict(
                baseline,
                caller=inst,
                mechanism=baseline["mechanism"]
                + " The true specialization receives the log leaf in a1, saved in "
                + reg
                + "; "
                + jump,
            )
        )
        attestations.write_text(json.dumps(att, indent=2) + "\n")
        proof["specialized highlight"] = dict(parent=edge, dispatch=jump)
    extract = "<xp_ffi::page_render::images::Physical as xp_core::assets::image::Services>::extract"
    stream = "xp_ffi::app::epub::book_owner::queries::image_stream"
    enter = "<xp_ffi::app::epub::EpubSession>::enter"
    if f"<{stream}>" not in blocks[extract]:
        # In a multi-owner image build, the book installs its stream in the extractor slot.
        install = "<xp_ffi::app::epub::EpubSession>::load_book"
        if install not in blocks or f"<{stream}>" not in blocks[install]:
            install = enter
        binding = re.search(
            r"addi\s+(\w+),\1,-?\d+ # \w+ <" + stream + r">\n[^\n]*\n[^\n]*sw\s+\1,(\d+)\((\w+)\)",
            blocks[install],
        )
        def base(block, register):
            return re.search(r"addi\s+" + register + "," + register + r",-?\d+ # (\w+) <", block)[1]

        if binding:
            slot = binding[2]
            store = base(blocks[install][:binding.start()], binding[3])
            setup = binding[0]
        else:
            binder = "xp_ffi::app::epub::book_owner::queries::bind_images"
            setter = "xp_ffi::page_render::images::set_extractor"
            bind = blocks[binder]
            start = re.search(r"addi\s+a1,a1,-?\d+ # \w+ <" + stream + r">", bind)
            if setter not in blocks:
                store, slot, setup = inline_binding(bind, stream)
            else:
                assert start and f"<{setter}>" in bind[start.end():].split("li\ta1,0")[0]
                # The setter saves the callback in a callee-saved register while clearing old page IDs.
                body = blocks[setter]
                saved = re.search(r"mv\s+(s\d+),a1", body)
                assert saved
                write = re.search(r"sw\s+" + saved[1] + r",(\d+)\((\w+)\)", body[saved.end():])
                assert write
                alias = re.search(r"mv\s+" + write[2] + r",(s\d+)", body[saved.end():][:write.start()])
                assert alias
                store = base(body, alias[1])
                slot = write[1]
                dispatch = instruction_edge(binder, setter)["instructions"][0]
                setup = " / ".join((start[0], dispatch, saved[0], alias[0], write[0]))
        load = re.search(r"lw\s+(\w+)," + slot + r"\((\w+)\)", blocks[extract])
        assert load and base(blocks[extract][:load.start()], load[2]) == store
        call = re.search(r"jalr\s+" + load[1] + r"\n", blocks[extract][load.end():])
        assert call
        proof["book image stream"] = [setup, store, load[0], call[0]]
        att["edges"].append(dict(caller=extract, callee=stream, kind="book image stream callback",
                                 source="rust/crates/xp-ffi/src/app/epub/book_owner/queries.rs",
                                 mechanism=" / ".join(proof["book image stream"])))
        attestations.write_text(json.dumps(att, indent=2) + "\n")
    keyboard_build = "<xp_ui::keyboard::owner::Render<xp_ffi::app::keyboard::NativeMemory>>::build"
    drop_reader = "<xp_ffi::app::stable_owner::StableOwner<xp_ffi::app::epub::EpubSession> as core::ops::drop::Drop>::drop"
    finish_entry = "<xp_ffi::app::epub::EpubSession>::finish_entry_load"
    load_book = "<xp_ffi::app::epub::EpubSession>::load_book"
    clipping_load = "<xp_ffi::app::clippings::Store<xp_ffi::app::clippings_native::Native, 16>>::load"
    clipping_parent = enter
    if finish_entry in by_name and load_book in by_name:
        clipping_parent = load_book
        for key, route in spec["routes"].items():
            steps = route["segments"]
            if enter not in steps or steps[-1] == enter:
                continue
            i = steps.index(enter)
            target = steps[i + 1]
            if any(edge["name"] == target for edge in by_name[enter]["calls"]):
                continue
            helpers = [finish_entry]
            if not any(edge["name"] == target for edge in by_name[finish_entry]["calls"]):
                helpers.append(load_book)
            transaction = "<xp_ffi::app::epub::book_owner::load::Context>::run"
            if target == "xp_core::book::load" and transaction in by_name:
                helpers.append(transaction)
            cached = "<xp_ffi::app::epub::EpubSession>::load_cached_bookmarks"
            if target.endswith(">::read_bookmarks") and cached in by_name:
                helpers.append(cached)
            chain = [enter, *helpers]
            if target != clipping_load:
                chain.append(target)
            proof.setdefault("book entry retry", {})[key] = [
                instruction_edge(caller, callee) for caller, callee in zip(chain, chain[1:])
            ]
            steps[i + 1:i + 1] = helpers
    prepare = "xp_ffi::font_sd::prepare"
    if prepare in by_name:
        visit = prepare + "::{closure#1}"
        fetch = "<xp_core::sdfont::pool::Cache>::fetch_advances"
        if fetch not in by_name:
            sites = re.findall(r"^([0-9a-f]+):[^\n]*\bjalr\s+\w+$", blocks[prepare], re.M)
            dwarf = subprocess.check_output(
                [options.tool_prefix + "addr2line", "-aiCf", "-e", options.elf, *sites], text=True
            )
            for target, method in sd_callbacks(dwarf, sites, prepare, fetch).items():
                old, = [e for e in att["edges"] if e["caller"] == fetch and e["callee"] == target]
                att["edges"].append(dict(old, caller=prepare, via=fetch, mechanism=old["mechanism"] + method))
            attestations.write_text(json.dumps(att, indent=2) + "\n")
        for name, route in spec["routes"].items():
            steps = route["segments"]
            for entry in ("xp_sd_font_prepare", "xp_sd_font_prepare_spans"):
                if entry not in steps:
                    continue
                i = steps.index(entry)
                path = [entry, prepare]
                if i + 1 == len(steps):
                    # The extraction prewarm route ends at the shared preparation frame.
                    assert name == "d1-child-enter-16"
                elif steps[i+1] == fetch and fetch not in by_name:
                    steps.pop(i+1)
                else:
                    # Both visits can reach BiDi and diagnostics. Charge the outlined visit too.
                    if visit in by_name and steps[i+1] != fetch:
                        path.append(visit)
                    path.append(steps[i+1])
                proof.setdefault("shared SD preparation", {})[name] = [
                    instruction_edge(a, b) for a, b in zip(path, path[1:])
                ]
                steps.insert(i+1, prepare)
                if visit in path:
                    steps.insert(i+2, visit)
    for pred, middle, succ in [
        (
            clipping_parent,
            "<xp_ffi::app::clippings_service::Service<xp_ffi::app::clippings::Store<xp_ffi::app::clippings_native::Native, 16>, xp_ffi::app::sync::ModelCell<xp_ffi::app::clippings_service::Phase>>>::with::<bool, xp_ffi::app::epub::session_book::load_clippings::{closure#0}>",
            "<xp_ffi::app::clippings::Store<xp_ffi::app::clippings_native::Native, 16>>::load",
        ),
        ("xp_sd_font_prepare_spans", "xp_ffi::font_registry::report", "xp_native_font_diagnostic"),
        (
            "<xp_ffi::app::epub::EpubSession>::activate_overlay_row",
            "<xp_ffi::app::epub::EpubSession>::activate_more_row",
            "<xp_ffi::app::epub::EpubSession>::add_bookmark",
        ),
        ("xp_ffi::app::keyboard::render", keyboard_build, "xp_ui::keyboard_view::view"),
        (
            "core::ptr::drop_glue::<xp_ffi::app::Owner>",
            drop_reader,
            "<xp_ffi::app::epub::section_owner::SectionSlot as core::ops::drop::Drop>::drop",
        ),
    ]:
        if middle not in by_name or f"<{succ}>" in blocks[pred]:
            continue
        for name, route in spec["routes"].items():
            steps = route["segments"]
            if pred in steps and steps[steps.index(pred) + 1 : steps.index(pred) + 2] == [succ]:
                proof.setdefault("outlined physical frames", {})[name] = [
                    instruction_edge(pred, middle),
                    instruction_edge(middle, succ),
                ]
                steps.insert(steps.index(pred) + 1, middle)


DIALOG_CREATE = "xp_ffi::app::dialog::create"
DIALOG_OWNER = "<xp_ffi::app::dialog::NativeMemory as xp_ui::utility::owner::storage::Memory>::owner"


def dialog_lifetimes(routes, blocks, proof, call_edge):
    # Memory::owner can survive as the alignment-setting tail to alloc_zeroed.
    if f"<{DIALOG_OWNER}>" in blocks[DIALOG_CREATE]:
        path = [DIALOG_CREATE, DIALOG_OWNER, "__rustc::__rust_alloc_zeroed",
                "<xp_ffi::InternalHeap as core::alloc::global::GlobalAlloc>::alloc", "heap_caps_malloc"]
        proof["dialog owner allocation"] = [call_edge(a, b) for a, b in zip(path, path[1:])]
        for name in ("r3-create-owner-allocate", "r3-native-library-DeleteBookByPath-owner",
                     "r3-native-library-RemoveRecentBook-owner"):
            steps = routes[name]["segments"]
            i = steps.index(DIALOG_CREATE) + 1
            linked.require(steps[i] == path[-1], f"{name}: expected dialog owner allocation")
            steps[i:i] = path[1:-1]

    # Other result consumers can still call pop's closure when with_result
    # inlines it. Inspect this caller and require its direct exit instruction.
    steps = routes["r3-exit-release"]["segments"]
    i, = [i for i, step in enumerate(steps) if step.startswith("<xp_ffi::app::dialog::Target>::with_result::")]
    caller, pop, exit_current = steps[i:i+3]
    linked.require(pop.endswith("::pop::<xp_ffi::app::App>::{closure#0}") and
                   exit_current.endswith("::exit_current::<xp_ffi::app::App>"), "unexpected dialog exit path")
    if f"<{pop}>" not in blocks[caller]:
        proof["inlined dialog pop"] = call_edge(caller, exit_current)
        del steps[i+1]


def rebind_dialog(spec, by_name, blocks, att, attestations, proof, instruction_edge):
    message = "<xp_ffi::app::dialog::NativeHost as xp_ui::utility::owner::Host>::paint::<xp_ui::utility::owner::message::Empty>"
    if message not in by_name:
        for name, route in spec["routes"].items():
            steps = route["segments"]
            if message not in steps:
                continue
            pos = steps.index(message)
            prior, following = steps[pos - 1], steps[pos + 1]
            assert prior == "<xp_ffi::app::dialog::Target>::enter" and following == "xp_ffi::app::scene::paint"
            proof.setdefault("inlined full-screen message", {})[name] = instruction_edge(prior, following)
            del steps[pos]
    dialog_target = "<xp_ffi::app::dialog::Target>::render"
    # The interval formatter now writes decimal digits directly into bounded storage.
    steps = spec["routes"]["r3-format"]["segments"]
    pos = steps.index(dialog_target)
    assert steps[pos + 1:pos + 3] == ["xp_dialog_format", "snprintf"]
    steps[pos + 1:] = [
        "<xp_ffi::app::dialog::NativeHost as xp_ui::utility::owner::Host>::format_number",
        "xp_ui::utility::owner::labels::format_number",
        "xp_ui::utility::owner::labels::decimal",
    ]
    proof["interval formatting"] = [
        instruction_edge(a, b) for a, b in zip(steps[pos:], steps[pos + 1:])
    ]
    dialog_view = "xp_ui::utility::owner::labels::View<xp_ffi::app::dialog::NativeHost>"
    dialog_host = "<xp_ffi::app::dialog::NativeHost as xp_ui::utility::owner::Host>::paint"
    old_host = dialog_host + "::<" + dialog_view + ">"
    old_callback = dialog_host + "::paint::<" + dialog_view + ">"
    new_callback = "xp_ffi::app::dialog::paint::<" + dialog_view + ">"
    if old_callback not in by_name and new_callback in by_name:
        # Both typed branches bind Paint.resource to the same dialog view thunk,
        # in their shared fallback painter if that keeps its own frame.
        painter = old_host if old_host in by_name else dialog_target
        bindings = [
            line.strip() for line in blocks[painter].splitlines() if "<" + new_callback + ">" in line
        ]
        if not bindings:
            bindings = [line.strip() for line in blocks[painter].splitlines()
                        if "<OUTLINED_FUNCTION_" in line and
                        f"<{new_callback}>" in blocks[line.split("<")[-1].rstrip(">")]]
        assert len(bindings) == (1 if painter == old_host else 2), bindings
        proof["dialog view callbacks"] = bindings
        for edge in list(att["edges"]):
            changed = {
                field: new_callback if edge[field] == old_callback else edge[field]
                for field in ("caller", "callee")
            }
            if any(changed[field] != edge[field] for field in changed):
                att["edges"].append(
                    dict(
                        edge,
                        **changed,
                        mechanism=edge["mechanism"]
                        + " Shared native dialog Paint resource binding: "
                        + " / ".join(bindings),
                    )
                )
        for name, row in spec["routes"].items():
            steps = row["segments"]
            if painter != old_host and old_host in steps:
                pos = steps.index(old_host)
                assert steps[pos - 1] == dialog_target
                proof.setdefault("folded dialog dispatch", {})[name] = instruction_edge(
                    steps[pos - 1], steps[pos + 1]
                )
                del steps[pos]
            if old_callback in steps:
                steps[steps.index(old_callback)] = new_callback
        attestations.write_text(json.dumps(att, indent=2) + "\n")
