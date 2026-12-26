"""Reconstruct native call boundaries after GCC whole-program optimization."""

import json
import re
import subprocess
from collections import defaultdict
from functools import cache
from pathlib import Path

from linked import _elf_words, aliases, require

DATA = Path(__file__).parent / "data"


HOME = "unchanged-home-header"


def direct_home(steps):
    """scene.rs:5-16,240-253 and home.rs: paint_buffered. Production calls Rust render directly."""
    i = steps.index("<xp_ffi::app::home::Home>::paint_frame")
    assert steps[i+2:i+4] == ["xp_ui_render", "xp_ui::ffi::render"]
    steps[i+1:i+3] = ["xp_ffi::app::home::paint_buffered", "xp_ffi::app::scene::paint"]


def constant_false(body):
    ops = [line.split(None, 2)[-1].split() for line in body.strip().splitlines()[1:]]
    return ops == [["li", "a0,0"], ["ret"]]


def callback_slot(image, symbols, addresses, name):
    # The non-LTO demangler numbers the table initializers in declaration
    # order, except for the two repeated signatures it numbers by overload.
    table = name.split("::")[0]
    index = int(re.search(r"#(\d+)\}::_FUN", name)[1]) - 1
    if table == "CLIPPING_PHYSICAL" and "::_FUN(void*" in name:
        index = 3 if "unsigned long" in name else 4
    entry, = re.findall(rf"^(\w+) (\w+) [Rr] {table}$", symbols, re.M)
    address, size = (int(n, 16) for n in entry)
    require(0 <= 4 * index < size, "callback outside table")
    pc, = _elf_words(image, address + index * 4, 1)
    target = addresses[pc]
    require(target.split("#")[0] == name.split("#")[0], f"wrong callback at {table}[{index}]")
    return target


def qualify(spec, functions, blocks, att, work, proof, prefix):
    # Both build profiles enter the decoder directly through the SDK ABI.
    for row in spec["routes"].values():
        steps = row["segments"]
        if "mz_inflate" in steps:
            i = steps.index("mz_inflate")
            assert steps[i+1:i+3] == ["mz_inflate_ex", "xp_inflate_step"]
            assert f"<{steps[i+3]}>" in blocks["mz_inflate"]
            del steps[i+1:i+3]
    if not any("[clone .lto_priv." in n for n in functions):
        return
    image = (work / "firmware.elf").read_bytes()
    symbols = (work / "symbols.txt").read_text()
    addresses = {int(v["address"], 16): k for k, v in functions.items()}
    folded = aliases(work, functions.values())
    clones = defaultdict(set)
    for n in functions:
        clones[n.split(" [clone")[0]].add(n)
    edges = {(e["caller"], e["callee"]): e for e in att["edges"]}
    dispatch = json.loads((DATA / "dispatch.json").read_text())
    helpers = {(a, b): paths for a, b, paths in json.loads((DATA / "linked-helpers.json").read_text())}
    proof["lto"] = evidence = {}

    @cache
    def physical(n):
        if n.startswith(("CLIPPING_PHYSICAL::", "XP_NETWORK_MODES_PHYSICAL::")):
            return callback_slot(image, symbols, addresses, n)
        if n == "XML_ParserCreate" and n not in functions:
            clone, = [x for x in functions if re.fullmatch(n + r"\.(?:part|constprop)\.\d+", x)]
            return clone
        if n in functions:
            return n
        if n in folded:
            return folded[n]
        choices = clones[n.split(" [clone")[0]]
        if len(choices) == 1:
            return next(iter(choices))
        require(not choices, f"ambiguous clone {n}")
        return None

    @cache
    def outgoing(n):
        return {x for x in re.findall(r"\s(?:jalr?|jr|j)\s+[^\n]*? <(.+)>$", blocks[n], re.M)
                if x in functions and x != n}

    def child(n, pattern):
        target, = [x for x in outgoing(n) if pattern in x]
        return target

    @cache
    def string_path(n, target, visited=()):
        require(n not in visited, "recursive string helper")
        paths = []
        for x in outgoing(n):
            if x == target:
                paths.append([x])
            elif x.startswith(("void std::__cxx11::basic_string<", "std::__cxx11::basic_string<")):
                rest = string_path(x, target, (*visited, n))
                if rest:
                    paths.append([x, *rest])
        return max(paths, key=lambda p: (sum(functions[x]["frame"] for x in p), p), default=[])

    @cache
    def rebind(a, b, old, target):
        source = edges.get((old, target))
        logical = old.split(" [clone .lto_priv.")[0]
        original = target.split(" [clone .lto_priv.")[0]
        if not source or original not in dispatch.get(logical, {}).get("targets", []):
            return
        if (a,b) != (old,target) or (logical,original) != (old,target):
            att["edges"].append(dict(source, caller=a, callee=b, via=logical, logical_target=original))

    def qualify_chain(label, row):
        steps = row["segments"]
        if label.startswith("mode-"):
            for i, step in enumerate(steps):
                if step.startswith("void freeink::ui::layoutText<freeink::ui::measureWrappedText("):
                    measure, = [x for x in functions if x.startswith("freeink::ui::measureWrappedText(")]
                    if steps[i-1] != measure:
                        steps.insert(i, measure)
                        break
        if label == HOME:
            direct_home(steps)
        for i in reversed(range(1, len(steps))):
            a, b = steps[i-1:i+1]
            if (a,b) in helpers and (not physical(a) or not physical(b)):
                middle, = helpers[a,b]
                steps[i:i] = middle
        result = []
        pending = []
        for i, n in enumerate(steps):
            current = physical(n)
            if not current:
                assert result and not n.startswith(("xp_", "<xp_", "core::")), n
                pending.append(n)
                continue
            if result:
                a = result[-1]
                if current not in outgoing(a):
                    successor = steps[i+1:i+2]
                    if current.startswith("operator new(") and "nothrow_t" in n and not successor:
                        assert "malloc" in outgoing(a)
                        current = "malloc"
                    if current == "operator new(unsigned int)" and a.startswith((
                            "NetworkModeSelectionActivity::NetworkModeSelectionActivity(",
                            "RustActivityAdapter::RustActivityAdapter(")) or (
                            current == "std::__throw_length_error(char const*)" and a.startswith("std::_Function_handler<")):
                        path = string_path(a, current)
                        assert path
                        result.extend(path[:-1])
                    if a == "xp_keyboard_deliver" and "::_M_construct" in current:
                        constructor = child(a, ">::basic_string(char const*, unsigned int,")
                        result.append(constructor)
                        current = child(constructor, "::_M_construct<char const*>")
                    if (steps[i-1], n) in edges and not re.search(r"\b(?:jalr|jr)\s+\w+$", blocks[a], re.M):
                        candidates = [t for t in outgoing(a) if t.startswith((
                            "std::default_delete<freeink::content::ContentDecryptor>::operator()(",
                            "serialization::fileOps(HalFile&)::{lambda(void*, unsigned char const*",
                            "freeink::ui::measureWrappedText(", "std::function<bool ("))
                            and re.search(r"\b(?:jalr|jr)\s+\w+$", blocks[t], re.M)]
                        if candidates:
                            a, = candidates
                            result.append(a)
                    if a == "ClipSelectionActivity::sampleLayout() const" and current.startswith("GfxRenderer::getTextWidth(") or (
                            a == "ClipSelectionActivity::loop()" and current.startswith(("OptionPopup::handleInput(", "xp_ui_selection_update"))):
                        assert constant_false(blocks["MappedInputManager::hasTouch() const"])
                        assert "xp_ui_selection_buttons" in outgoing("ClipSelectionActivity::loop()")
                        assert not re.search(r"\b(?:jalr|jr)\s+\w+$", blocks[a], re.M)
                        evidence[label] = dict(button_only=steps[i:])
                        break
                    if ("std::nothrow_t" in n and n.startswith("operator new") and successor == ["malloc"]
                            or n == "fiFontFree" and successor == ["heap_caps_free"]):
                        if a.startswith("ReaderChromeCommands::reserve("):
                            result.append(child(a, "makeUniqueNoThrow<XpUiCommand"))
                        assert successor[0] in outgoing(result[-1])
                        continue
                    if current == "pthread_mutex_init":
                        parent = child(a, "PersistableStoreBase::PersistableStoreBase(")
                        result.extend([parent, child(parent, "__gthread_mutex_init_function(")])
                    if "::_M_create(" in current and "::_M_construct" in a and successor == ["operator new(unsigned int)"]:
                        assert successor[0] in outgoing(a)
                        continue
                    if "::_M_create(" in current and "::_M_assign(" in a:
                        current = child(a, "::_M_create(")
                    if current == "operator new(unsigned int)" and "::_M_create(" in a:
                        result.append(child(a, "::_S_allocate("))
                    rebind(a, current, steps[i-1], n)
                if pending:
                    evidence.setdefault(label, []).append([a, pending, current])
                    pending = []
            result.append(current)
        if pending:
            evidence.setdefault(label, []).append([result[-1], pending, None])
        row["segments"] = result


    for label, row in spec["routes"].items():
        qualify_chain(label, row)
        if row.get("allowance"):
            extra = {"segments": row["allowance"]}
            qualify_chain(label + "/allowance", extra)
            row["allowance"] = extra["segments"]
    prove_inlining(work, prefix, blocks, evidence)


def inline_trace(names, trace):
    # GCC numbers the keyboard lambda by signature in the LTO debug data.
    trace = [n.removesuffix(" requires !(is_array_v<OptionPopup>)") for n in trace]
    cursor = 0
    for name in reversed(names):
        if name.startswith("freeink::ui::keyboard<0u>") and "::{lambda" in name:
            name = name.replace("#2}", "#1}")
        if name not in trace[cursor:]:
            return False
        cursor = trace.index(name, cursor) + 1
    return True


def prove_inlining(work, prefix, blocks, evidence):
    gaps = {(a, tuple(missing), b) for rows in evidence.values() if isinstance(rows, list)
            for a, missing, b in rows}
    sites = {a: re.findall(r"^\s*(\w+):\s+\w+\s+(?:j|jal|jalr|jr)\s", blocks[a], re.M)
             for a in {a for a, _, _ in gaps}}
    output = subprocess.check_output(
        [prefix + "addr2line", "-aifC", "-e", work / "firmware.elf"], text=True,
        input="".join("0x" + pc + "\n" for pcs in sites.values() for pc in pcs))
    traces = {m[1]: m[2].strip().splitlines()[::2] for m in re.finditer(
        r"^0x(\w+)\n([\s\S]*?)(?=^0x|\Z)", output, re.M)}
    records = []
    for a, missing, b in sorted(gaps, key=str):
        if a.startswith("MappedInputManager::decodeSwipe(") and not b:
            assert len(missing) == 1 and missing[0].startswith("GfxRenderer::tapToLogical(")
            assert constant_false(blocks[a])
            continue
        matches = [pc for pc in sites[a] if inline_trace(missing, traces[pc])]
        require(matches, f"no linked inline trace: {a}, {missing}, {b}")
        records.append(dict(owner=a, inlined=missing, next=b, sites=matches))
    (work / "inline-sites.json").write_text(json.dumps(records, indent=2) + "\n")
