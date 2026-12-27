"""Account for fixed C3 SRAM and screen IRAM moves. No firmware execution.

The root list is a safety policy, not a prediction of which interrupts fire.
A direct edge to flash is a review finding even if a guard restores the cache.
Unknown indirect transfers pin all IRAM candidates without fabricating direct
edges. The map, symbol ranges and disassembly must come from the same link.
"""

import argparse
import bisect
import json
import re
import struct
import subprocess
import sys
from collections import Counter, defaultdict, deque
from dataclasses import asdict, dataclass, replace
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from link_map import checked_map  # noqa: E402

IRAM = ".iram0.text"
FLASH = ".flash.text"
FIXED = (IRAM, ".iram0.text_end", ".dram0.data", ".noinit", ".dram0.bss")
SDK = {Path(p).name for p in re.findall(
    r"=symlink://(freeink-sdk/\S+)", (ROOT / "platformio.ini").read_text())}
PROJECT = {p.name for p in (ROOT / "lib").iterdir() if p.is_dir()}


@dataclass(frozen=True)
class Row:
    address: int
    size: int
    section: str
    owner: str
    archive: str
    obj: str
    symbol: str
    linkage: str = ""
    inferred_from: str = ""


def classify(path):
    """Use the actual archive or PlatformIO library, not the symbol language."""
    if path == "*fill*":
        return "fill", "", ""
    if path == "(merged strings)":
        return "shared", "", path
    if path.endswith(".ltrans.o"):
        return "LTO", "", Path(path).name
    member = re.search(r"([^/]+\.a)\((.+)\)$", path)
    if member:
        archive, obj = member.groups()
        return ("Rust" if archive == "libxp_ffi.a" else "framework"), archive, obj
    lib = re.search(r"(?:^|/)lib[0-9a-f]{3}/([^/]+)/(.+)", path)
    if lib:
        name, obj = lib.groups()
        if name in SDK:
            return "SDK", name, obj
        if name in PROJECT:
            return "C++", name, obj
        return "framework", name, obj
    if "/src/" in path:
        return "C++", "", path.split("/src/", 1)[1]
    return "framework", "", Path(path).name


def source_rows(rows, raw, reference):
    """Attribute LTO output only on a unique original object and linkage name.

    Keep the actual release input object. Mark inferred owners separately.
    Local names used by several objects and anonymous bytes stay unattributed.
    """
    origins = defaultdict(set)
    for prev in reference:
        if prev["linkage"] and prev["owner"] not in ("LTO", "fill") and not prev["inferred_from"]:
            origins[prev["section"], prev["linkage"]].add((prev["owner"], prev["archive"], prev["obj"]))
    for row in rows:
        name = raw.get(row.address, (0, ""))[1]
        row = replace(row, linkage=name)
        if row.owner == "LTO":
            key = re.sub(r"\.lto_priv\.\d+$", "", name)
            matches = origins[row.section, key]
            if len(matches) == 1:
                owner, archive, obj = next(iter(matches))
                row = replace(row, owner=owner, inferred_from=f"{archive}/{obj}".lstrip("/"))
        yield row


def symbols(text):
    # Keep address identity even if several static functions have the same name.
    sized, labels = {}, {}
    for line in text.splitlines():
        fields = line.split(None, 3)
        if len(fields) < 3:
            continue
        addr = int(fields[0], 16)
        if len(fields[1]) == 1:
            labels[line.split(None, 2)[2]] = addr
        else:
            size = int(fields[1], 16)
            if size > sized.get(addr, (0,))[0]:
                sized[addr] = size, fields[3]
    return sized, labels


def sections(text):
    live = text.split("Linker script and memory map", 1)[1].split("Cross Reference Table")[0]
    return {name: (int(addr, 16), int(size, 16), body) for name, addr, size, body in re.findall(
        r"^(\.\S+)\s+(0x\w+)\s+(0x\w+)(.*?)(?=^\.|\Z)", live, re.M | re.S)}


def inputs(body):
    # GNU ld lists merged strings at the current location without advancing
    # it, then gives the shared pool to one final string input.
    pending = None
    for match in re.finditer(
        r"^ (?:(\S+)\s+)? *(0x[\da-f]+) +(0x[\da-f]+) *([^\n]*)$", body, re.M
    ):
        kind, addr, length, path = match.groups()
        addr, length = int(addr, 16), int(length, 16)
        if not length:
            continue
        if pending:
            if pending[0] != addr:
                yield pending
            pending = None
        if kind == "*fill*":
            yield addr, length, "*fill*"
        elif not path.endswith((".o", ".o)")):
            raise ValueError(f"unknown map input {match[0]}")
        elif ".str1." in (kind or ""):
            pending = addr, length, "(merged strings)"
        else:
            yield addr, length, path
    if pending:
        yield pending


def partition(section, extent, sized, starts):
    """Charge each input byte once. Do not silently count missing inputs as padding."""
    base, size, body = extent
    cursor = base
    for addr, length, path in inputs(body):
        if addr != cursor:
            raise ValueError(f"{section}: gap or overlap at {cursor:#x}, next {addr:#x}")
        end = cursor + length
        owner = classify(path)
        # A map input may hold multiple symbols or unsized assembly.
        for i in range(bisect.bisect_left(starts, cursor), bisect.bisect_left(starts, end)):
            pos = starts[i]
            count, name = sized[pos]
            if pos + count <= cursor:  # Nested entry in a shared body, e.g. __riscv_save_10.
                continue
            if pos < cursor or pos + count > end or path == "*fill*":
                raise ValueError(f"{name} at {pos:#x} crosses an input boundary in {section}")
            if pos > cursor:
                yield Row(cursor, pos - cursor, section, *owner, "(unnamed)")
            yield Row(pos, count, section, *owner, name)
            cursor = pos + count
        if cursor < end:
            yield Row(cursor, end - cursor, section, *owner, path if path == "*fill*" else "(unnamed)")
        cursor = end
    if cursor != base + size:
        raise ValueError(f"{section}: incomplete at {cursor:#x}")


def root(row):
    name = row.symbol
    # Include flash ISR entries in the audit even if their interrupts may be masked.
    if re.search(r"(^|_)(isr|irq)($|_|\()|FromISR|Isr|_interrupt_handler|_intr_handler|ProcessFiq", name):
        if not re.search(r"\.isra|_isr_(handler_add|handler_remove|register|service|region)", name):
            return "interrupt"
    if row.section != IRAM:
        return ""
    if name == "call_start_cpu0":
        return "boot"
    if name == "_vector_table" or row.obj in ("portasm.S.o", "vectors.S.o", "vectors_intc.S.o"):
        return "vectors"
    if re.search(r"panic|abort|assert|exception|backtrace", name, re.I):
        return "panic"
    if row.archive == "libspi_flash.a" or re.search(r"flash|cache|memspi|spi1_", name):
        return "flash"
    if re.search(r"sleep|wake|retention", name, re.I):
        return "sleep"
    if re.search(r"timer|tick_hook|SysTick", name, re.I):
        return "timer"
    if re.search(r"dma|spi|X3BandTransfer|gpio_intr_service", name, re.I):
        return "DMA/SPI/GPIO"
    return ""


# objdump renders AUIPC + JALR pairs with an absolute address after '#'.
# Include tail calls, compressed jumps and branches into a different body.
TRANSFER = re.compile(
    r"^([\da-f]+):\s+[\da-f]+\s+(j|jal|jalr|jr|b(?:eq|ne|lt|ge|gt|le)u?z?)\s+(.+)"
)


def transfers(lines):
    for line in lines:
        m = TRANSFER.match(line)
        if not m:
            continue
        pc, op, args = m.groups()
        if op in ("jr", "jalr"):
            if op == "jr" and args.strip() == "ra":
                continue
            target = re.search(r"#\s*([\da-f]+)\b", args)
        else:
            target = re.match(r"(?:[^\s,]+,)*([\da-f]+)\b", args)
        yield int(pc, 16), int(target[1], 16) if target else None


def closure(code, calls):
    starts = sorted(code)

    def containing(pc):
        i = bisect.bisect_right(starts, pc) - 1
        if i >= 0 and pc < starts[i] + code[starts[i]].size:
            return starts[i]
        return None

    roots = {a: kind for a in starts if (kind := root(code[a]))}
    edges = defaultdict(dict)
    unknown = defaultdict(list)
    for pc, target in calls:
        caller = containing(pc)
        if caller is None:
            continue
        callee = containing(target) if target is not None else None
        if callee is None:
            if target is None or not (0x40000000 <= target < 0x40080000):
                unknown[caller].append(pc)
        elif caller != callee:
            edges[caller].setdefault(callee, pc)
            # A caller spanning a cache-disable operation must itself be checked.
            name = code[callee].symbol
            if re.match(r"spi_flash_disable|esp_cache_suspend|suspend_cache|s_stop_cache|cache_disable", name):
                roots.setdefault(caller, "cache guard caller")
            elif re.match(r"(esp_flash|spi_flash_chip_\w+|memspi_host)_(write|erase|program)", name):
                roots.setdefault(caller, "write/erase caller")

    # Also compute the narrower closure that never passes through flash.
    # A cache restore can make later flash calls legal, so report both.
    def walk(iram_only):
        queue = deque(a for a in sorted(roots) if not iram_only or code[a].section == IRAM)
        seen = dict.fromkeys(queue)
        while queue:
            caller = queue.popleft()
            for callee in sorted(edges[caller]):
                if iram_only and code[callee].section != IRAM:
                    continue
                if callee not in seen:
                    seen[callee] = caller
                    queue.append(callee)
        return seen

    local = walk(True)
    seen = walk(False)
    violations = [
        (a, pc, b) for a in seen if code[a].section == IRAM
        for b, pc in sorted(edges[a].items()) if code[b].section == FLASH
    ]
    indirect = [(a, pc) for a in seen for pc in unknown.get(a, ())]
    status = {}
    for a in starts:
        if code[a].section == IRAM:
            if a in local:
                status[a] = "direct"
            elif a in seen:
                status[a] = "via flash"
            elif indirect or code[a].symbol == "(unnamed)":
                status[a] = "unresolved"
            else:
                status[a] = "movable"
    # Prefer a witness wholly in IRAM if both routes reach the same body.
    seen.update(local)
    return status, roots, seen, indirect, violations


def read_table(prefix, elf, addr, size, layout):
    dump = subprocess.check_output([prefix + "objdump", "-s", f"--start-address={addr}",
                                    f"--stop-address={addr + size}", elf], text=True)
    data = bytes.fromhex("".join(line[9:45] for line in dump.splitlines()
                                 if re.match(r"^ [\da-f]{8} ", line)))
    if len(data) != size:
        raise ValueError("incomplete memory region table")
    return list(struct.iter_unpack(layout, data))


def analyze(elf, prefix, hot, reference):
    mapped = sections(checked_map(elf, prefix=prefix))
    sized, labels = symbols(subprocess.check_output([prefix + "nm", "-nSC", elf], text=True))
    starts = sorted(sized)
    rows = [row for section in FIXED for row in partition(section, mapped[section], sized, starts)]
    raw, _ = symbols(subprocess.check_output([prefix + "nm", "-nS", elf], text=True))
    rows = list(source_rows(rows, raw, reference))
    iram = labels["_iram_end"] - labels["_iram_start"]
    aligned = (mapped[IRAM][1] + 16 + 511) & ~511
    if iram != aligned or iram != sum(r.size for r in rows if r.section.startswith(".iram")):
        raise ValueError("IRAM extent mismatch")
    heap = labels["_heap_start"]
    base, alias, _ = mapped[".dram0.dummy"]
    if alias != iram or base + alias != mapped[".dram0.data"][0]:
        raise ValueError("unexpected IRAM alias")
    static = sum(r.size for r in rows if not r.section.startswith(".iram"))
    # C3 heap_memory_layout.h: five words per region and two per reservation.
    addr, size = next((a, n) for a, (n, name) in sized.items() if name == "soc_memory_regions")
    regions = read_table(prefix, elf, addr, size, "<5I")
    start = labels["soc_reserved_memory_region_start"]
    reserved = read_table(prefix, elf, start, labels["soc_reserved_memory_region_end"] - start, "<2I")
    if (base, base + alias) not in reserved or (base + alias, heap) not in reserved:
        raise ValueError("unexpected SRAM reservations")
    limit = next(start + n for start, n, *_ in regions if start <= heap < start + n)

    code = {r.address: r for r in rows if r.section == IRAM and r.owner != "fill"}
    flash, length, _ = mapped[FLASH]
    for a, (n, name) in sized.items():
        if flash <= a < flash + length:
            code[a] = Row(a, n, FLASH, "", "", "", name)
    args = [prefix + "objdump", "-d", "-j", IRAM, "-j", FLASH, elf]
    with subprocess.Popen(args, text=True, stdout=subprocess.PIPE) as proc:
        status, roots, seen, indirect, violations = closure(code, transfers(proc.stdout))
        if proc.wait():
            raise ValueError("disassembly failed")

    def describe(a):
        return f"{a:#x} {code[a].symbol}"

    if not roots or not any(a in seen and seen[a] is not None for a in status):
        raise ValueError("missing C3 roots or disassembly edges")
    totals = Counter(direct=0, unresolved=0, movable=0)
    # Unsized assembly labels are useful for auditing the unnamed intervals.
    assembly = {hex(a): name for name, a in labels.items()
                if labels["_iram_start"] <= a < labels["_iram_end"] and a not in sized}
    hot_bytes = Counter()
    for a, state in status.items():
        totals[state] += code[a].size
        if code[a].symbol in hot:
            hot_bytes[state] += code[a].size
    by_section = defaultdict(Counter)
    by_archive = defaultdict(Counter)
    for row in rows:
        by_section[row.section][row.owner] += row.size
        group = "LTO" if row.obj.endswith(".ltrans.o") else (row.archive or row.owner)
        by_archive[row.section][group] += row.size
    if sum(totals.values()) + by_section[IRAM]["fill"] != mapped[IRAM][1]:
        raise ValueError("IRAM classification mismatch")
    return dict(
        iram=iram, iram_start=hex(labels["_iram_start"]), iram_end=hex(labels["_iram_end"]),
        static=static, heap_start=hex(heap), fixed=heap - base,
        gap=heap - base - iram - static, region_end=hex(limit), raw_region=limit - heap,
        regions=regions, reserved=reserved, residency=totals, hot=hot_bytes,
        by_section=by_section, by_archive=by_archive, assembly=assembly,
        # 16 B prefetch guard and a 512 B split line in the C3 linker script.
        first_iram_saving=mapped[IRAM][1] + 16 - (iram - 512),
        # Keep flash intermediates so a witness can be traced back to a root.
        parents={describe(a): describe(b) for a, b in seen.items() if b is not None},
        roots={describe(a): kind for a, kind in sorted(roots.items())},
        indirect=[(describe(a), hex(pc)) for a, pc in indirect],
        violations=[(describe(a), hex(pc), describe(b)) for a, pc, b in violations],
        rows=[dict(asdict(r), status=status.get(r.address), hot=r.symbol in hot) for r in rows],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    parser.add_argument("--hot", type=Path, help="one hot function name per line")
    parser.add_argument("--owner-reference", type=Path, help="non-LTO report for this same revision")
    args = parser.parse_args()
    names = set(args.hot.read_text().splitlines()) if args.hot else set()
    reference = json.loads(args.owner_reference.read_text())["rows"] if args.owner_reference else []
    print(json.dumps(analyze(args.elf, args.tool_prefix, names, reference), indent=2))
