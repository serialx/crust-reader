"""Qualify the linked theme writer and queued-render continuations on the X3."""

from functools import cache
import json
from pathlib import Path
import re

from settings_rows import DELAY, NEW, DELETE, delay_paths


def theme_vtables(block, tables):
    names = set(re.findall(r"<vtable for (\w+)\+0x8>", block))
    # A zero low immediate has no symbol comment. Require the adjacent
    # self-move and object vptr store, then resolve the address in this ELF.
    for high in re.findall(
        r"lui\s+a5,0x([0-9a-f]+)\n[0-9a-f]+:\s+00078793\s+mv\s+a5,a5\n"
        r"[0-9a-f]+:\s+[0-9a-f]+\s+sw\s+a5,0\(a0\)\n", block
    ):
        address = int(high, 16) << 12
        matches = [name for name, (base, _) in tables.items() if base + 8 == address]
        assert len(matches) == 1, (address, matches)
        names.add(matches[0])
    return names


def child_bounds(n, frame, children, bound):
    """Keep the largest byte count, then the lexicographically first chain of function names."""
    best = {"returning": (frame, [n])}
    for c in sorted(children):
        for k, (size, path) in bound(c).items():
            total, chain = frame + size, [n, *path]
            if k not in best or (-total, chain) < (-best[k][0], best[k][1]):
                best[k] = (total, chain)
    return best


def qualify(im, ph, render_chain, input_prefixes, logger_bytes, limits):
    phys = {r["name"]: r for r in ph["functions"]}
    assert im.digest == ph["elf_sha256"]
    rom = json.loads((Path(__file__).parent / "data/rom.json").read_text())
    evidence = {}
    result = {}

    def link(*path):
        for a, b in zip(path, path[1:]):
            im.edge(a, b)
        return list(path)

    def report(key, task, paths, extra=0):
        path = max(paths, key=lambda p: sum(im.frame[n] for n in p))
        total = sum(im.frame[n] for n in path) + extra
        result[key] = dict(
            task=task, total=total, margin=limits[task] - total, chain=path, extra=extra
        )
        assert result[key]["margin"] >= 800, (key, result[key])

    render = "ActivityManager::renderTaskLoop()"
    root = ["vPortTaskWrapper", "ActivityManager::renderTaskTrampoline(void*)", render]
    assert render_chain[:len(root)] == root
    link(render, DELAY)
    body = im.blocks[render]
    (flag,) = im.lines(render, r"lbu\s+a5,.*<UITheme::instance\+0x126>$")
    branch = re.search(
        r"bnez\s+a5,([0-9a-f]+) <", body.split(flag, 1)[1].splitlines()[2]
    )
    assert branch, flag
    wait = body.split("\n" + branch[1] + ":", 1)[1].splitlines()
    assert re.search(r"li\s+a0,1$", wait[0]) and "<vTaskDelay>" in wait[2], wait[:3]
    resume = re.search(r"\sj\s+([0-9a-f]+) <", wait[3])
    assert resume and flag in body.split("\n" + resume[1] + ":", 1)[1].splitlines()[1]
    evidence["render admission"] = [
        flag,
        *body.split(flag, 1)[1].splitlines()[1:3],
        *wait[:4],
    ]
    ds = delay_paths(im)
    for fatal in [False, True]:
        report(
            "render/delay/" + ("assert" if fatal else "returning"),
            "render",
            [root + p for p in ds if (p[-1] == "__assert_func") == fatal],
            ph["C_fatal"] - im.frame["__assert_func"] if fatal else 0,
        )
    session = "xp_ffi::app::settings::section::create" in im.frame
    apply = "xp_settings_shell_theme_reload" if session else im.one("SettingsActivity::applyUiSettingChange(")
    change = im.one("UITheme::changeTheme(") if any(n.startswith("UITheme::changeTheme(") for n in im.blocks) else apply
    setter = im.one("UITheme::setTheme(")
    take = im.one("RenderLock::RenderLock(RenderLock::Mode)")
    give = "RenderLock::~RenderLock()"
    logger = "logPrintf(char const*, char const*, char const*, ...)"
    if session:
        # Toggle and picker confirmation now share Visit::commit. The root
        # also reloads the current theme on section return, without a change.
        owners = {im.one("<crust_settings::section::Visit>::commit::")}
        assert len(input_prefixes) == 2 and {p[-1] for p in input_prefixes} == owners
        prefixes = [p + [apply] for p in input_prefixes]
    else:
        prefixes = [
            [*p[:-1], apply]
            for p in input_prefixes
            if apply in im.outgoing(p[-2])
        ]
        owners = {p[-2] for p in prefixes}
        assert len(owners) == 2 and owners == {
            n
            for n, b in im.blocks.items()
            if "<" + apply + ">" in b and apply in im.outgoing(n)
        }
    for n in owners:
        link(n, apply)
    if change != apply:
        im.edge(apply, change)
        prefixes = [p + [change] for p in prefixes]
        assert im.outgoing(change) == {take, give, setter}
    else:
        assert im.outgoing(change) >= {take, give, setter}
    evidence["blocking mode"] = im.lines(change, r"li\s+a1,0$") + im.lines(
        take, r"neg\s+a1,a1"
    )

    # Full frames, even across restored tail transfers.
    def paths(*suffix):
        link(change, *suffix)
        return [p + list(suffix) for p in prefixes]

    for n, child in [(take, "xQueueSemaphoreTake"), (give, "xQueueGenericSend")]:
        cap = phys[child]["shared_capsule"]
        assert cap and cap >= im.frame[child]
        report(
            "loop/" + child + "/qualified",
            "loop",
            paths(n, child),
            cap - im.frame[child],
        )
    report(
        "loop/take-assert",
        "loop",
        paths(take, "__assert_func"),
        ph["C_fatal"] - im.frame["__assert_func"],
    )
    roots = im.outgoing(setter)
    nothrow = "operator new(unsigned int, std::nothrow_t const&)"
    cover = "UITheme::supportsCoverGrid()"
    unique = {
        n for n in roots if n.startswith(("std::unique_ptr<", "std::__uniq_ptr_impl<"))
    }
    folded = nothrow not in roots
    if folded:
        nothrow = "malloc"
    assert len(unique) == (2 if folded else 3) and roots == {NEW, nothrow, logger, cover, *unique}, roots
    for kind, cap in ph["roots"][NEW].items():
        report(
            "loop/setTheme/new/" + kind,
            "loop",
            paths(setter, NEW),
            cap["bytes"] - im.frame[NEW],
        )
    if not folded:
        link(nothrow, "malloc")
    link(NEW, "malloc")
    report(
        "loop/setTheme/nothrow",
        "loop",
        paths(setter, nothrow),
        ph["roots"][NEW]["returning"]["bytes"] - im.frame[NEW],
    )
    themes = {"BaseTheme", "LyraTheme", "RoundedRaffTheme", "Lyra3CoversTheme"}
    if folded:
        stores = re.findall(r"addi\s+s1,s1,-?\d+ # (\w+) <[^\n]+\n[^\n]+addi\s+a5,s1,(\d+)\n"
                            r"(?:[^\n]+mv\s+[^\n]+\n)?[^\n]+sw\s+a5,0\(a0\)", im.blocks[setter])
        assert {int(a, 16) + int(b) for a,b in stores} == {im.tables[t][0] + 8 for t in themes}, stores
    else:
        assert theme_vtables(im.blocks[setter], im.tables) == themes
    for u in sorted(unique):
        for table in sorted(themes if "BaseTheme" in u else {"LyraTheme"}):
            cleanup = [u]
            if folded and "BaseTheme" in u:
                helper, = im.outgoing(u)
                assert helper.startswith("std::default_delete<BaseTheme>::operator()(")
                cleanup.append(im.edge(u, helper))
            destructor = im.virtual(cleanup[-1], 4, table)
            assert destructor == table + "::~" + table + "()"
            link(destructor, DELETE)
            report(
                "loop/setTheme/dispose/" + u + "/" + table,
                "loop",
                [p + [*cleanup, destructor, DELETE] for p in paths(setter)],
                ph["roots"][DELETE]["returning"]["bytes"] - im.frame[DELETE],
            )
    formats = [
        im.bytes_at(int(a, 16), 64).split(b"\0")[0].decode()
        for a in re.findall(r"addi\s+a2,a2,-?\d+ # ([a-f0-9]+) <", im.blocks[setter])
    ]
    # For a page-aligned format, addi a2,a2,0 disassembles as mv a2,a2.
    for high in re.findall(r"lui\s+a2,0x(3c[0-9a-f]+)\n(?:[^\n]*\n){0,2}[^\n]*mv\s+a2,a2\n", im.blocks[setter]):
        formats.append(im.bytes_at(int(high, 16) << 12, 64).split(b"\0")[0].decode())
    # UITheme.cpp:51-74. Four LOG_DBG selections and one unconditional
    # allocation error. The release build retains only the latter.
    expected = {"OOM: Lyra theme"}
    # src/main.cpp logs this independent LOG_DBG on every sleep entry.
    # Activity::onEnter is no longer linked when all launches are Rust-owned.
    if b"Entering deep sleep\n\0" in im.blob:
        expected.update("Using " + name + " theme" for name in ("Classic", "Lyra", "RoundedRaff", "Lyra 3 Covers"))
    assert sorted(t.strip() for t in formats) == sorted(expected), formats
    evidence["logger formats"] = formats
    report(
        "loop/setTheme/log",
        "loop",
        paths(setter, logger),
        logger_bytes - im.frame[logger],
    )

    # Compute full direct and tail closure of the ESP heap query and queue operations.
    # Unbound transfers must be resolved. memcpy/memset use the pinned ROM costs.
    # The info query supplies a non-null walker to tlsf_walk_pool.
    info = "multi_heap_get_info_impl"
    walk = "tlsf_walk_pool"
    callback = "multi_heap_get_info_tlsf"
    link(info, walk)
    im.indirect(walk, callback, "s1", im.initializer(info, callback))

    @cache
    def bound(n):
        if n == "__assert_func":
            return {"assert": (ph["C_fatal"], [n])}
        children = set()
        external = []
        for line in im.blocks[n].splitlines()[1:]:
            if not re.search(r"\s(?:j(?:alr?|r)?|b(?:eq|ne|ge|lt|gt|le)\w*)\s", line):
                continue
            m = re.search(r" <(.+)>$", line)
            if not m:
                assert n == walk and re.search(r"jalr\s+s1$", line), (n, line)
                children.add(callback)
                continue
            target = m[1]
            if target.startswith(n + "+0x"):
                continue
            if target not in im.frame:
                assert target in rom, (n, target)
                external.append((rom[target], target))
                continue
            im.edge(n, target)
            children.add(target)
        best = child_bounds(n, im.frame[n], children, bound)
        for cost, target in external:
            if im.frame[n] + cost > best["returning"][0]:
                best["returning"] = (im.frame[n] + cost, [n])
        return best

    for suffix in [
        [setter, cover],
        [take, "xQueueSemaphoreTake"],
        [give, "xQueueGenericSend"],
    ]:
        pre = paths(*suffix)
        for kind, (size, chain) in bound(suffix[-1]).items():
            extended = [p + chain[1:] for p in pre]
            report(
                "loop/" + suffix[-1] + "/" + kind,
                "loop",
                extended,
                size - sum(im.frame[n] for n in chain),
            )
    assert len(result) == (20 if folded else 24), result.keys()
    return {"routes": result, "evidence": evidence}
