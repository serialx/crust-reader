"""Linked bounds for the two callers of the Settings section row guard."""

import re
import struct
import inline_sites
from pathlib import Path

from linked import OUTLINED_LINK

SECTION = "SettingsActivity"
SCENE = SECTION + "::buildRustScene(XpUiScene&)"
REBUILD = SECTION + "::rebuildSettings()"
ROWS = SECTION + "::rebuildRowItems()"
NEW = "operator new(unsigned int)"
DELETE = "operator delete(void*, unsigned int)"
DELAY = "vTaskDelay"
LOOP = "SettingsUiActivity::loop()"
TOGGLE = SECTION + "::toggleSelectedSetting()"


def throw_target(im):
    return "__wrap___cxa_throw" if "__wrap___cxa_throw" in im.frame else "__cxa_throw"


def allocation_paths(im, root, path=()):
    """Follow every linked standard-library helper through to the allocation or throw."""
    assert root not in path, ("recursive allocation helper", root)
    path = (*path, root)
    if root in (NEW, DELETE) or root.startswith("std::__throw_"):
        yield path
        return
    assert not re.search(r"\b(?:jalr|jr)\s+(?!ra\b)\w+$", im.blocks[root], re.M), root
    for child in sorted(im.outgoing(root)):
        if child.startswith(("I18n::", "mem", "strlen")):
            continue
        assert child in (NEW, DELETE) or child.startswith(("void std::", "std::")), child
        im.edge(root, child)
        yield from allocation_paths(im, child, path)


def outlined_rebuild(im, physical, prefix, record):
    paths = list(allocation_paths(im, ROWS))
    assign, = [n for n in im.outgoing(ROWS) if "::_M_fill_assign(" in n]
    assert any("::_M_allocate(" in n for n in im.outgoing(assign)), (assign, "vector growth")
    for pattern in (">::basic_string(std::", "::_M_assign("):
        operation, = [n for n in im.outgoing(assign) if pattern in n]
        assert len(im.proof[assign, operation]) == 2, (assign, operation)
    fatal = physical["roots"][NEW]["fatal"]
    assert fatal["chain"] == [NEW, throw_target(im)]
    im.edge(*fatal["chain"])
    assert fatal["bytes"] == im.frame[NEW] + physical["C_fatal"]
    for owner in ("::_M_realloc_append", "::_M_fill_assign", "::_M_assign", "::_M_construct"):
        assert any(path[-1] == NEW and any(owner in step for step in path) for path in paths), (ROWS, owner)
    for terminal in (NEW, DELETE):
        assert any(path[1].startswith("std::_Vector_base") and path[-1] == terminal for path in paths), (ROWS, terminal)
    assert {path[-1] for path in paths if path[-1].startswith("std::__throw")} == {
        "std::__throw_bad_alloc()", "std::__throw_bad_array_new_length()", "std::__throw_length_error(char const*)"}
    for index, path in enumerate(paths):
        root = path[-1]
        if root in (NEW, DELETE):
            costs = {kind: row["bytes"] for kind, row in physical["roots"][root].items()}
        else:
            costs = {"fatal": physical["C_fatal"]}
        label = f"linked-{index}"
        if root == NEW:
            label = "descriptor-reserve-growth" if "::_M_realloc_append" in path[1] else label
            if "::_M_fill_assign" in path[1]:
                label = "string-vector-growth"
                if "::_M_assign" in path[2]:
                    label = "string-copy-growth"
                elif any("::_M_construct" in step for step in path):
                    label = "string-fill-growth"
        if root == NEW and path[1].startswith("std::_Vector_base"):
            label = "descriptor-reserve"
        for kind, cost in costs.items():
            if cost < im.frame[root]:
                assert root == DELETE and kind == "fatal" and cost < 0, (root,kind,cost)
                continue
            record(f"settings-rows/rebuild/{label}/{kind}", "render", prefix + list(path),
                   extra=cost - im.frame[root])


def rebuild_bounds(im, physical, linked, prefix, record):
    linked(SCENE, ROWS)
    assign_targets = [n for n in im.outgoing(ROWS) if "::_M_fill_assign(" in n]
    assert len(assign_targets) == 1, (ROWS, "string vector assign", assign_targets)
    assign, = assign_targets
    if NEW not in im.outgoing(ROWS):
        return outlined_rebuild(im, physical, prefix, record)
    # reserve and push_back growth are both inlined into rebuildRowItems.
    linked(ROWS, NEW)
    assert len(im.proof[ROWS, NEW]) == 2, (ROWS, "descriptor reserve and growth", im.proof[ROWS, NEW])
    linked(ROWS, assign, NEW)
    fill_targets = [n for n in im.outgoing(assign) if "std::__do_uninit_fill_n<" in n]
    assert len(fill_targets) == 1, (assign, "string fill", fill_targets)
    fill, = fill_targets
    linked(assign, fill)
    assert len(im.proof[assign, fill]) == 2, (assign, "fill new storage or extend within capacity")
    copy, = [n for n in im.outgoing(assign) if "::_M_assign(" in n]
    create, = [n for n in im.outgoing(fill) if "::_M_create(" in n]
    dispose, = [n for n in im.outgoing(copy) if "::_M_dispose(" in n]
    destroy, = [n for n in im.outgoing(assign) if n.endswith("::~vector()")]
    paths = {
        "descriptor-reserve-growth": [ROWS, NEW],
        "descriptor-release": [ROWS, DELETE],
        "string-vector-growth": [ROWS, assign, NEW],
        "string-copy-growth": [ROWS, assign, copy, create, NEW],
        "string-fill-growth": [ROWS, assign, fill, create, NEW],
        "string-copy-release": [ROWS, assign, copy, dispose, DELETE],
        "string-vector-release": [ROWS, assign, destroy, dispose, DELETE],
    }
    length_error = "std::__throw_length_error(char const*)"
    bad_alloc = "std::__throw_bad_alloc()"
    for caller, errors in ((ROWS, [length_error]), (assign, [length_error]), (create, [length_error, bad_alloc])):
        for error in errors:
            linked(caller, error)
    for key in ("descriptor-reserve-growth", "string-vector-growth", "string-fill-growth", "string-copy-growth"):
        path = paths[key][:-1]
        for error in (length_error, bad_alloc):
            if error in im.outgoing(path[-1]):
                linked(*path, error)
                record("settings-rows/rebuild/" + key + "/" + error, "render", prefix + path + [error],
                       extra=physical["C_fatal"] - im.frame[error])
    for label, path in paths.items():
        linked(*path)
        root = path[-1]
        for kind, capsule in physical["roots"][root].items():
            # The qualified physical capsule includes its own root frame.
            extra = capsule["bytes"] - im.frame[root]
            if kind == "fatal" and root == NEW:
                assert capsule["chain"] == [NEW, throw_target(im)], capsule
                linked(*capsule["chain"])
                assert capsule["bytes"] == im.frame[NEW] + physical["C_fatal"]
            if extra >= 0:
                record("settings-rows/rebuild/" + label + "/" + kind, "render", prefix + path, extra=extra)


def delivery_lines():
    """Locate both arms in this checkout, even if earlier edits moved them."""
    source = Path(__file__).resolve().parents[2] / "rust/crates/xp-ffi/src/app/mod.rs"
    lines = source.read_text().splitlines()
    start, = [i for i, line in enumerate(lines) if "fn deliver_result(&self, parent: Target," in line]
    sites = {}
    for arm, argument in (("TextClosed", "core::ptr::null()"), ("Legacy", "original")):
        call = f"(self.legacy.deliver_result)(parent.as_ptr(), {argument})"
        line, = [i for i in range(start, len(lines)) if call in lines[i]]
        assert any("ActivityResult::" + arm in s for s in lines[line-5:line])
        sites[line + 1] = arm
    return sites


def bind_delivery(im, caller, deliver):
    table = "ActivityManager::begin(XpAppRuntime const&)::legacy"
    addr, _ = im.objects[table]
    target, = struct.unpack("<I", im.bytes_at(addr + 32, 4))
    assert im.address[target] == deliver, (table, target, deliver)

    # LLVM can share the dispatch, or tail-call for TextClosed and call for
    # Legacy. A register alone is ambiguous: Files reuses a5 later on.
    sites = delivery_lines()
    instructions = im.blocks[caller].splitlines()[1:]
    slot = re.compile(r"\blw\s+(\w+),32\(a\d\)$")
    jump = re.compile(r"\b(?:jr|jalr)\s+(\w+)$")
    candidates = [(i, line.strip()) for i, line in enumerate(instructions)
                  if slot.search(line) or jump.search(line)]
    assert candidates, caller
    pcs = [line.split(":")[0] for _, line in candidates]
    locations = inline_sites.source_lines(im.addr2line, im.elf, pcs)
    loads, transfers = {}, {}
    for (i, line), location in zip(candidates, locations, strict=True):
        match = re.search(r"\bcrates/xp-ffi/src/app/mod\.rs:(\d+)\b", location)
        arm = sites.get(int(match[1])) if match else None
        load = slot.search(line)
        if not load and not arm:
            continue
        records = loads if load else transfers
        assert arm and arm not in records, (caller, line, location)
        records[arm] = (i, (load or jump.search(line))[1], line, location)

    # LLVM can fold both calls into one unlabelled jalr. Require a fall-through
    # from one checked load and a direct jump from the other to that exact PC.
    shared = {}
    if not transfers and loads.keys() == {"TextClosed", "Legacy"}:
        paths = {}
        for arm, (start, _, _, _) in loads.items():
            for i in range(start + 1, len(instructions)):
                line = instructions[i].strip()
                if re.match(r"^[0-9a-f]+:\s+[0-9a-f]+\s+(?:b\w+|j|jr|jal|jalr|ret)\b", line):
                    direct = re.search(r"\bj\s+([0-9a-f]+)\b", line)
                    paths[arm] = (i, direct[1] if direct else line.split(":")[0], bool(direct))
                    break
        assert len(paths) == 2 and sum(p[2] for p in paths.values()) == 1, paths
        pc, = {p[1] for p in paths.values()}
        call, = [line for _, line in candidates if line.startswith(pc + ":")]
        indirect = jump.search(call)
        assert indirect, call
        for arm, (i, _, direct) in paths.items():
            transfers[arm] = (i, indirect[1], call, None)
            if direct:
                shared[arm] = instructions[i].strip()
    assert loads and loads.keys() == transfers.keys(), (caller, loads, transfers)
    evidence = [f"{table}+32 = {target:#x}"]
    for arm, (i, register, load, location) in loads.items():
        j, dest, transfer, _ = transfers[arm]
        assert i < j and register == dest, (caller, load, transfer)
        evidence.extend([f"{arm} at {location}", load])
        # A tail dispatch can restore saved registers via an outlined
        # epilogue. Check that it returns through t0 and preserves the slot.
        writes = re.compile(rf"\s\w+\s+{register},")
        branch = re.compile(r"\s(?:b\w+|j|jr|jal|jalr|ret)\b")
        for line in instructions[i+1:j]:
            assert not writes.search(line), (caller, line)
            if branch.search(line):
                helper = OUTLINED_LINK.search(line)
                assert helper, (caller, line)
                body = im.blocks[helper[1]].splitlines()[1:]
                assert re.search(r"\bjr\s+t0$", body[-1]), helper[1]
                assert not any(writes.search(op) or branch.search(op) for op in body[:-1]), helper[1]
                evidence.append(line.strip())
        if arm in shared:
            evidence.append(shared[arm])
        evidence.append(transfer)
    im.proof[caller, deliver] = evidence


def handler_initializer(im, owner, handler):
    # At a 4 KiB boundary objdump prints addi rd,rd,0 as an unlabelled mv.
    # Verify the complete address and the register in both instruction words.
    address = int(im.blocks[handler].split()[0], 16)
    if address & 0xfff:
        return im.initializer(owner, handler)
    pairs = []
    lines = im.blocks[owner].splitlines()
    for first, second in zip(lines, lines[1:]):
        high = re.fullmatch(r"(\w+):\s+([0-9a-f]{8})\s+lui\s+(\w+),0x([0-9a-f]+)", first)
        if not high or int(high[4], 16) << 12 != address:
            continue
        reg = high[3]
        load = rf"addi\s+{reg},{reg},0 # {address:x} <{re.escape(handler)}>"
        low = re.fullmatch(rf"(\w+):\s+([0-9a-f]{{8}})\s+(?:mv\s+{reg},{reg}|{load})", second)
        if not low or int(low[1], 16) != int(high[1], 16) + 4:
            continue
        rd = (int(high[2], 16) >> 7) & 31
        lui = address | (rd << 7) | 0x37
        addi = (rd << 15) | (rd << 7) | 0x13
        if rd and int(high[2], 16) == lui and int(low[2], 16) == addi:
            pairs.append([first, second])
    assert len(pairs) == 1, (owner, handler, pairs)
    return pairs[0]


def input_prefixes(im, routes, linked):
    def prefixes_to(symbol):
        prefixes = set()
        for r in routes.values():
            if r["task"] == "loop":
                chain = [f["name"] for f in r["frames"]]
                if symbol in chain:
                    prefixes.add(tuple(chain[:chain.index(symbol) + 1]))
        assert prefixes, symbol
        return [list(p) for p in sorted(prefixes)]

    def virtual(caller, offset, expected):
        assert im.virtual(caller, offset, SECTION) == expected, (caller, offset, expected)
        return expected

    prefix, = prefixes_to(LOOP)
    virtual(prefix[-2], 24, LOOP)
    adapter = "RustActivityAdapter::loop()"
    apply = "SettingsUiActivity::applyRustEffect(XpUiEffect const&)"
    activate = SECTION + "::activateIndex(int)"
    linked(LOOP, adapter)
    virtual(adapter, 108, apply)
    virtual(apply, 128, activate)
    owner = TOGGLE if TOGGLE in im.frame else activate
    toggle = prefix + [adapter, apply, activate]
    if owner != activate:
        toggle.append(im.edge(activate, owner))
    paths = [toggle + [im.edge(owner, REBUILD)]]

    enter = im.one("ActivityManager::begin(XpAppRuntime const&)::{lambda(void*)#2}::_FUN")
    entered = virtual(enter, 12, SECTION + "::onEnter()")
    paths.extend(p + linked(entered, REBUILD) for p in prefixes_to(enter))

    custom = virtual(LOOP, 164, SECTION + "::handleCustomInput()")
    popup = im.one("OptionPopup::handleInput(")
    invoke = "OptionPopup::confirmSelection()"
    popup_prefix = prefix + linked(custom, popup, invoke)
    deliver = im.one("ActivityManager::begin(XpAppRuntime const&)::{lambda(void*, void const*)#1}::_FUN")
    # These children (text, language, and font settings) return a native
    # ActivityResult. Join the audited native with_result and delivery edges
    # at the shared pop closure, while with_result still holds the child result.
    # Library was the last native result handler in the frozen chains.
    # Check App's actual delivery call and the legacy table's ninth slot.
    from files_rebind import DELIVER
    pop, = {p[-2] for p in prefixes_to(DELIVER) if ">::pop::<" in p[-2]}
    im.edge(pop, DELIVER)
    bind_delivery(im, DELIVER, deliver)
    delivery = [p + [DELIVER, deliver] for p in prefixes_to(pop) if "::with_result::receive" in p[-2]]
    assert delivery, pop
    handlers = sorted(n for n in im.frame if TOGGLE + "::{lambda" in n and "::_M_invoke(" in n
                      and REBUILD in im.outgoing(n))
    assert sum("void (int)" in n for n in handlers) == 3 and len(handlers) == 6, handlers
    picker = "SettingsActivity::openUiFontPicker()"
    if any(picker + "::{lambda" in n for n in im.frame):
        # SettingsActivity.cpp:549,582-619. Picker confirmation also rebuilds rows.
        if picker in im.frame:
            im.edge(owner, picker)
        selected, = [n for n in im.frame if picker + "::{lambda" in n and "::_M_invoke(" in n and REBUILD in im.outgoing(n)]
        handlers.append(selected)
    for handler in handlers:
        binding = handler_initializer(im, picker if picker in handler and picker in im.frame else owner, handler)
        parents = [popup_prefix] if "void (int)" in handler else delivery
        for parent in parents:
            im.indirect(parent[-1], handler, "a5" if parent[-1] == invoke else "s0", binding)
            paths.append(parent + linked(handler, REBUILD))
    expected = {entered, owner, *handlers}
    parents = {n for n, block in im.blocks.items() if "<" + REBUILD + ">" in block and REBUILD in im.outgoing(n)}
    assert parents == expected, ("row rebuild callers", parents.symmetric_difference(expected))
    return paths


# All direct calls and tail transfers reachable from a one-tick task delay.
# Charge the assertion capsule separately, even on invalid kernel state.
SCHEDULER = {
    DELAY: "vTaskSuspendAll prvAddCurrentTaskToDelayedList xTaskResumeAll vPortYield __assert_func",
    "prvAddCurrentTaskToDelayedList": "uxListRemove vListInsert",
    "xTaskResumeAll": "__assert_func prvResetNextTaskUnblockTime vPortEnterCritical vPortExitCritical vPortYield xTaskIncrementTick",
    "xTaskIncrementTick": "__assert_func prvResetNextTaskUnblockTime",
    "vPortYield": "esp_crosscore_int_send_yield vPortYieldFromISR",
    "esp_crosscore_int_send_yield": "esp_crosscore_int_send",
    "esp_crosscore_int_send": "__assert_func vPortEnterCritical vPortExitCritical",
    "vPortEnterCritical": "xPortSetInterruptMaskFromISR",
    "vPortExitCritical": "__assert_func vPortClearInterruptMaskFromISR",
}


def delay_paths(im, root=DELAY):
    if root == "__assert_func":
        return [[root]]
    expected = set(SCHEDULER.get(root, "").split())
    targets = set()
    for line in im.blocks[root].splitlines()[1:]:
        if re.search(r"\s(?:j(?:alr?|r)?|b(?:eq|ne|ge|lt|gt|le)\w*)\s", line):
            site = re.search(r" <(.+)>$", line)
            assert site, (root, "unbound scheduler transfer", line)
            target = site[1]
            if not target.startswith(root + "+0x"):
                targets.add(target)
    assert targets == expected, (root, expected, targets)
    for child in sorted(expected):
        im.edge(root, child)
    return [[root, *tail] for c in sorted(expected) for tail in delay_paths(im, c)] or [[root]]


def guard_bounds(im, physical, linked, record, peak, prefixes, guard):
    delays = delay_paths(im)
    for task, paths in prefixes.items():
        caller, = {p[-1] for p in paths}
        linked(caller, guard, DELAY)
        entries = [p + [guard] for p in paths]
        for name, tails in (("acquire", [p for p in delays if p[-1] != "__assert_func"]),
                            ("acquire-assert", [p for p in delays if p[-1] == "__assert_func"])):
            extra = physical["C_fatal"] - im.frame["__assert_func"] if name == "acquire-assert" else 0
            chain = max((p + tail for p in entries for tail in tails), key=lambda c: peak(c, extra, False))
            record("settings-rows/" + task + "/" + name, task, chain, extra=extra)


def check_coverage(routes):
    required = {f"settings-rows/{task}/{op}" for task in ("loop", "render")
                for op in ("acquire", "acquire-assert", "release")}
    for op in ("descriptor-reserve-growth", "string-vector-growth", "string-fill-growth", "string-copy-growth"):
        required.update(f"settings-rows/rebuild/{op}/{kind}" for kind in ("returning", "fatal"))
    if any(k.startswith("settings-rows/rebuild/linked-") for k in routes):
        required.update(f"settings-rows/rebuild/descriptor-reserve/{kind}" for kind in ("returning", "fatal"))
    missing = required.difference(routes)
    assert not missing, ("missing settings row continuation", sorted(missing))


ATOMIC_LOAD = "std::atomic<bool>::load(std::memory_order) const"


def qualify(im, physical, routes, linked, render_prefix, record, peak):
    guard = im.one("SettingsRowsLock::SettingsRowsLock(SettingsRowsLock::State&")
    if ATOMIC_LOAD in im.outgoing(guard):
        assert im.outgoing(guard) == {DELAY, ATOMIC_LOAD}, (guard, im.outgoing(guard))
        im.edge(guard, ATOMIC_LOAD)
        # The outlined load is a zero-frame leaf, dominated by the existing delay continuation.
        words = re.findall(r"^\s*[0-9a-f]+:\s+([0-9a-f]+)\s", im.blocks[ATOMIC_LOAD], re.M)
        assert im.frame[ATOMIC_LOAD] == 0 and words == [
            "0330000f", "00054503", "0330000f", "00a03533", "8082"
        ], (ATOMIC_LOAD, words)
    else:
        assert im.outgoing(guard) == {DELAY}, (guard, im.outgoing(guard))
        im.lines(guard, r"lbu\s+a5,0\(s0\)")
    guard_fields = [*im.lines(guard, r"sb\s+a2,4\(a0\)"), *im.lines(guard, r"sw\s+a1,0\(a0\)")]
    prefixes = {"loop": input_prefixes(im, routes, linked), "render": [render_prefix]}
    guard_bounds(im, physical, linked, record, peak, prefixes, guard)
    rebuild_bounds(im, physical, linked, render_prefix, record)
    releases = {}
    acquire_sites = {}
    for task, paths in prefixes.items():
        caller, = {p[-1] for p in paths}
        # The constructor receives the stack address of the guard. Its first
        # word holds state and byte four holds the owner. Both destructors
        # inline the indexed, fenced store; there is no release callee.
        site, = im.proof[caller, guard]
        prologue = im.blocks[caller].split(site, 1)[0].splitlines()[-5:]
        if any("mv\ta0,s3" in line for line in prologue):
            # The loop guard's address survives the RenderLock constructor.
            setup = [line for line in im.blocks[caller].split(site, 1)[0].splitlines()
                     if re.search(r"\b(?:addi|lw|mv)\s+s3,", line)][-1]
            assert "addi\ts3,sp," in setup
            prologue.insert(0, setup)
            offsets = [re.search(r"addi\s+s3,sp,(\d+)$", setup)[1]]
        else:
            for index, line in enumerate(prologue):
                if "<RenderLock::RenderLock(" in line:
                    prologue = prologue[index + 1:]
            offsets = [m[1] for line in prologue if (m := re.search(r"addi\s+a0,sp,(\d+)$", line))]
        assert len(offsets) == 1, (caller, "guard address", prologue)
        owner = 0 if task == "loop" else 1
        assert any(re.search(rf"li\s+a2,{owner}$", line) for line in prologue), (caller, "guard owner", prologue)
        acquire_sites[task] = [*prologue, site]
        offset = int(offsets[0])
        ops = [rf"lbu\s+a4,{offset + 4}\(sp\)", rf"lw\s+a5,{offset}\(sp\)(?:\n[^\n]+\baddi\s+s0,sp,-?\d+)?", r"fence\s+rw,rw",
               r"add\s+a5,a5,a4", r"sb\s+zero,0\(a5\)", r"fence\s+rw,rw"]
        pattern = "\n".join(r"[^\n]+\b" + op for op in ops)
        stores = re.findall(pattern, im.blocks[caller])
        assert len(stores) == 1, (caller, "guard release", stores)
        releases[task] = stores[0].splitlines()
        chain = max(paths, key=lambda c: peak(c, 0, False))
        record("settings-rows/" + task + "/release", task, chain)
    return dict(acquire=guard, guard_fields=guard_fields, acquire_sites=acquire_sites, release_sites=releases,
                input_prefixes=sorted(set(tuple(p) for p in prefixes["loop"])))
