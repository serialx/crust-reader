"""Follow the X3 RV32 instructions that construct the DrawTarget reference in SDK Frame.

Addresses for stack and heap objects are distinct representatives. SDK frame layout
is pinned: Frame::target_ is its first word. The renderer, presentation and active
key keep their memory across passes. Each owner call starts with fresh stack data.
"""

import re
from functools import cache

# Distinct addresses for live C++ objects and the two independent paints.
RENDERER, PRESENTATION, ACTIVITY = 0x100000, 0x110000, 0x120000
STACK, HEAP = 0x200000, 0x300000
LOADS = {"lw": 4, "lhu": 2, "lh": 2, "lbu": 1, "lb": 1}
STORES = {"sw": 4, "sh": 2, "sb": 1}


def write(mem, addr, width, value):
    assert addr is not None and addr != 0, "unresolved write in widget selector"
    for i in range(width):
        mem[addr + i] = None if value is None else (value >> (8 * i)) & 255


def read(mem, addr, width):
    if addr is None:
        return None
    parts = [mem.get(addr + i) for i in range(width)]
    if None not in parts:
        return int.from_bytes(bytes(parts), "little")
    return None


def prove(im, header, key, predicate, keyboard_selector, sdk, prepared):
    # HeaderPaint.h takes the target itself. An SDK widget takes its frame.
    own = header.startswith("paintPrepared(")
    painter = im.one("header_paint::paint(" if own else "void freeink::ui::header<1u>")
    widgets = {painter, im.one("void freeink::ui::keyboard<0u>")}
    tables = {im.tables[t][0] + 8: t for t in (sdk, prepared)}
    ctor = im.one("PreparedScreenText::PreparedScreenText(")
    selectors = {predicate, keyboard_selector}
    evidence = {}

    @cache
    def body(name):
        rows = []
        for line in im.blocks[name].splitlines()[1:]:
            m = re.fullmatch(r"\s*([0-9a-f]+):\s+[0-9a-f]+\s+(\w+)\s*(.*)", line)
            assert m, (name, line)
            pc, op, args = m.groups()
            target = re.search(r" <(.+)>$", args)
            operands = args.split(" # ")[0].split(" <")[0].split(",")
            rows.append((int(pc, 16), op, operands, target[1] if target else None, line.strip()))
        return rows, {r[0]: i for i, r in enumerate(rows)}

    # Unknown input fields fork both sides of a branch. Unknown loads stay
    # unknown. An unresolved write, control transfer, or widget vptr fails.
    def paths(name, regs, mem, trace, depth=0):
        assert depth < 8, name
        rows, index = body(name)
        todo = [(0, regs.copy(), mem.copy(), trace)]
        forks = 0
        while todo:
            i, r, m, log = todo.pop()
            for _ in range(500):
                pc, op, args, target, line = rows[i]
                i += 1
                d = args[0]
                if name in selectors:
                    # Addresses are representative. Only null tests and member
                    # access may depend on their value in the selector.
                    if op in ("beq", "bne"):
                        assert all(r.get(reg) in range(5) for reg in args[:2]), ("non-phase comparison", line)
                    if op in ("and", "or", "neg", "slli", "add"):
                        raise ValueError(("unqualified selector address arithmetic", line))
                if op == "ret":
                    if name in selectors:
                        log += [(line, f"return a0={r.get('a0')}")]
                    yield r, m, log
                    break
                if op == "j":
                    i = index[int(d, 16)]
                    continue
                if op in ("beq", "bne", "beqz", "bnez"):
                    left = r.get(d)
                    right = 0 if op.endswith("z") else r.get(args[1])
                    jump = index[int(args[-1], 16)]
                    known = left is not None and right is not None
                    taken = (left == right) == op.startswith("beq")
                    if name in selectors or (name in (header, key) and d == "a0"):
                        assert known, ("unresolved selector branch", line)
                        log += [(line, "taken" if taken else "fall through")]
                    if not known:
                        forks += 1
                        assert forks < 128, ("unbounded selector input branches", name, line)
                        todo.append((jump, r.copy(), m.copy(), log))
                    elif taken:
                        i = jump
                    continue
                if op in ("jal", "jalr"):
                    assert target, ("unknown call", name, line)
                    a0, a1, a2 = (r.get(k) for k in ("a0", "a1", "a2"))
                    value = None
                    if target in widgets:
                        ptr = a0 if own and target == painter else read(m, a0, 4)
                        vptr = read(m, ptr, 4)
                        assert vptr in tables, (name, line, ptr, vptr)
                        log += [(line, f"Widget at {a0:#x}, target at {ptr:#x}, vptr {vptr:#x} ({tables[vptr]})")]
                        yield dict(r, widget_target=tables[vptr]), m, log
                        break
                    if target in selectors or target.startswith(("(anonymous namespace)::Sequence<",
                                                                 "std::unique_ptr<")):
                        if target in selectors:
                            log += [(line, f"a0={a0}, a1={a1}")]
                            assert a0 == RENDERER, ("wrong renderer passed to selector", line)
                            if target == keyboard_selector:
                                assert read(m, a1, 4) == im.tables[sdk][0] + 8, ("buffered keyboard argument", line)
                        nested = dict(r, ra=rows[i][0])
                        outcomes = list(paths(target, nested, m, log, depth + 1))
                        assert len(outcomes) == 1, target
                        returned, m, log = outcomes[0]
                        assert returned["sp"] == r["sp"] and returned["ra"] == nested["ra"], target
                        r = returned
                        value = r.get("a0")
                    elif target == "operator new(unsigned int, std::nothrow_t const&)":
                        assert a0 and a0 < 4096
                        value = 0 if m.get("fail_new") else m["next_heap"]
                        if value:
                            m["next_heap"] += (a0 + 15) & ~15
                    elif target in ("memcpy", "memset"):
                        assert a0 and a2 is not None and 0 <= a2 < 4096
                        for j in range(a2):
                            write(m, a0 + j, 1, a1 if target == "memset" else read(m, a1 + j, 1))
                        value = a0
                    elif target.startswith("GfxRenderer::getOrientedViewableTRBL("):
                        for reg in ("a1", "a2", "a3", "a4"):
                            write(m, r[reg], 4, None)
                    # These known query/log routines never receive our Frame
                    # or write the presentation's selected target.
                    elif not target.startswith(("GfxRenderer::getScreenWidth(", "GfxRenderer::getScreenHeight(",
                                                "I18n::getInstance(", "I18n::get(", "logPrintf(")):
                        raise ValueError(("unqualified selector call", name, line))
                    # Apply the RISC-V caller-save contract for every external call.
                    for reg in (*("a" + str(j) for j in range(8)), *("t" + str(j) for j in range(7)), "ra"):
                        r.pop(reg, None)
                    r["a0"] = value
                    continue
                if op in LOADS or op in STORES:
                    off, base = re.fullmatch(r"(-?\d+)\((\w+)\)", args[1]).groups()
                    addr = None if r.get(base) is None else (r[base] + int(off)) & 0xffffffff
                    if op in STORES:
                        write(m, addr, STORES[op], r.get(d))
                        phase_store = name.startswith("PreparedScreenText::") and (
                            addr == RENDERER or PRESENTATION <= addr < PRESENTATION + 64)
                        if phase_store or r.get(d) in tables or (name in (header, key) and read(m, r.get(d), 4) in tables):
                            log += [(line, f"store {r.get(d)} at {addr:#x}")]
                    else:
                        value = read(m, addr, LOADS[op])
                        if op in ("lh", "lb") and value is not None and value >> (8 * LOADS[op] - 1):
                            value -= 1 << (8 * LOADS[op])
                        r[d] = value
                    if name in selectors and op in LOADS:
                        log += [(line, f"{d}={value}")]
                    continue
                if op in ("li", "lui", "auipc"):
                    n = int(args[1], 0)
                    value = n if op == "li" else (n << 12) + (pc if op == "auipc" else 0)
                elif op in ("mv", "snez", "seqz", "neg"):
                    a = r.get(args[1])
                    value = None if a is None else {"mv": a, "snez": int(a != 0), "seqz": int(a == 0), "neg": -a}[op]
                elif op in ("addi", "add", "and", "or", "slli"):
                    a = r.get(args[1])
                    b = int(args[2], 0) if op in ("addi", "slli") else r.get(args[2])
                    if a is None or b is None:
                        value = None
                    elif op in ("addi", "add"):
                        value = a + b
                    elif op == "slli":
                        value = a << b
                    else:
                        value = a & b if op == "and" else a | b
                else:
                    raise ValueError(("unqualified selector instruction", name, line))
                r[d] = None if value is None else value & 0xffffffff
                if (name in selectors and op == "mv") or r[d] in tables or read(m, r[d], 4) in tables:
                    log += [(line, f"{d}={r[d]}")]
                if name in (header, key) and op == "addi" and args[1] == "sp" and d in ("a0", "a1", "a4"):
                    log += [(line, f"{d}={r[d]:#x}")]
            else:
                raise ValueError(("unbounded widget argument path", name))

    def call(name, mem, *args):
        regs = {"sp": STACK, "zero": 0, **{f"a{i}": v for i, v in enumerate(args)}}
        return list(paths(name, regs, mem, []))

    # Begin with an active outer presentation. The scoped constructor clears
    # renderer.preparedText before buffered paint. Execute the actual pass
    # transitions so each selector sees the phase and pointers that code wrote.
    for owner in (header, key):
        memory = {"next_heap": HEAP}
        write(memory, RENDERER, 4, PRESENTATION + 0x100)
        write(memory, ACTIVITY + 28, 4, RENDERER)  # base Activity::renderer reference in the X3 ABI
        (_, memory, lifecycle), = call(ctor, memory, PRESENTATION, RENDERER)
        phases = {}
        args = ((RENDERER,) if own else (ACTIVITY, RENDERER)) if owner == header else (ACTIVITY, ACTIVITY + 512, ACTIVITY + 1024)

        def paint(case, initial, expected):
            outcomes = call(owner, initial, *args)
            actual = {regs.get("widget_target") for regs, _, _ in outcomes}
            assert actual == {expected}, ("widget selector target", owner, case, actual, expected)
            # Caller stack scratch is dead. Every input-dependent path must
            # agree on every retained presentation and heap byte.
            def retained(m):
                return {k: v for k, v in m.items() if isinstance(k, str) or not STACK - 4096 <= k < STACK}
            memory = retained(outcomes[0][1])
            assert all(retained(m) == memory for _, m, _ in outcomes)
            phases[case] = dict(table=actual.pop(), owner_paths=len(outcomes), lifecycle=lifecycle.copy(), witness=outcomes[0][2])
            return memory

        def start_replay(initial, history):
            for transition in ("finishPass", "beginBand"):
                (returned, initial, writes), = call(f"PreparedScreenText::{transition}()", initial, PRESENTATION)
                history.extend(writes)
                assert returned["a0"] == 1, transition
            return initial

        memory = paint("buffered", memory, sdk)
        (_, memory, writes), = call("PreparedScreenText::beginPreparation()", memory, PRESENTATION)
        lifecycle.extend(writes)
        empty = memory
        memory = paint("preparation", memory, prepared)
        if owner == key:
            memory = paint("preparation with retained target", memory, prepared)
            paint("preparation allocation failure", dict(empty, fail_new=True), None)
        paint("replay", start_replay(memory, lifecycle), prepared)
        if owner == key:
            paint("replay without a prepared key", start_replay(empty, []), None)
        evidence[owner] = phases
    return evidence
