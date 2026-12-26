"""Keep the ESP32-C3 Rust calls within reach of RISC-V JAL."""
from collections import Counter
import re
import subprocess

# Leave room for growth at either end of the Rust text.
JAL_REACH = 1 << 20
REACH_SLACK = 64 << 10


def check_reach(link_map):
    """Bound every Rust call, including sites not exercised by a test."""
    live = link_map.partition("Linker script and memory map")[2]
    text = re.search(r"^\.flash\.text\s+0x.*?(?=^\.|\Z)", live, re.M | re.S)
    if not text:
        raise ValueError("missing C3 flash text")
    body = text[0]
    inputs = [(int(start, 16), int(size, 16)) for start, size in re.findall(
        r"^ +(?:\.\S+ +)?(0x\w+) +(0x\w+) +[^\n]*libxp_ffi\.a\(", body, re.M)]
    jumps = [int(addr, 16) for addr in re.findall(r"^ +(0x\w+) +xp_call_\w+$", body, re.M)]
    if not inputs or not jumps:
        raise ValueError("missing Rust flash text or C3 jump stubs")
    # Selected callees follow the outlined family and precede the stubs.
    # Bound the entire interval, even if some sections were collected.
    outlined = [int(addr, 16) for addr in re.findall(
        r"^ +\.text\.OUTLINED_FUNCTION_\S+\s+(0x\w+) +0x\w+ +[^\n]*libxp_ffi\.a\(", body, re.M)]
    if not outlined:
        raise ValueError("missing C3 outlined functions")
    first = min(addr for addr, size in inputs if size)
    end = max(addr + size for addr, size in inputs if size)
    # Offsets are even, from -2^20 through 2^20 - 2. Use the last possible PC.
    spare = min(JAL_REACH - 2 - (max(jumps) - first), JAL_REACH - (end - 2 - min(outlined + jumps)))
    if spare < REACH_SLACK:
        raise ValueError(f"C3 Rust JAL slack {spare} B below {REACH_SLACK} B")
    return spare


def function_sizes(headers):
    sections = {name: int(size, 16) for name, size in re.findall(
        r"^ *\d+ (\.text\.\S+) +([\da-f]+) ", headers, re.M)}
    if not sections:
        raise ValueError("missing Rust function sections")
    return sections


def call_sites(relocations):
    caller = None
    for line in relocations.splitlines():
        if line.startswith("RELOCATION RECORDS FOR ["):
            caller = line.split("[", 1)[1].split("]", 1)[0]
        elif caller and caller.startswith(".text.") and "R_RISCV_CALL" in line:
            offset, _, target = line.split()
            yield caller, int(offset, 16), target


def midpoint(body):
    remaining = sum(body.values()) // 2
    for name, size in body.items():
        if remaining <= 0:
            break
        yield name
        remaining -= size


def shared_callees(body, outlined, sites):
    # Estimate POS2 addresses before the final link. Start with each AUIPC
    # pair relaxed to JAL. Only the linker knows which sections survive GC.
    calls = Counter(caller for caller, _, _ in sites)
    offsets = {}
    end = 0
    sizes = body | outlined
    for name in [*midpoint(body), *outlined, *body]:
        if name in offsets:
            continue
        offsets[name] = end
        end += sizes[name] - 4 * calls[name]

    incoming = Counter()
    targets = {name.removeprefix(".text.").removeprefix("unlikely."): name for name in body}
    for caller, offset, target in sites:
        callee = targets.get(target)
        if callee:
            distance = offsets[callee] - (offsets[caller] + offset)
            if not -JAL_REACH <= distance < JAL_REACH:
                incoming[callee] += 1

    # Prioritize repeated long calls. Moving a one-off target can lose two
    # compressed jumps for the same four bytes. Break ties in compiler order.
    space = 2 * (JAL_REACH - REACH_SLACK) - end - sum(outlined.values())
    selected = set()
    for name in sorted(body, key=lambda n: incoming[n], reverse=True):
        if incoming[name] < 2:
            break
        if body[name] <= space:
            selected.add(name)
            space -= body[name]
    return selected


def sections_before_stubs(sections, relocations=""):
    """Centre shared code while retaining compiler order within each group."""
    outlined = {n: s for n, s in sections.items() if n.startswith(".text.OUTLINED_FUNCTION_")}
    body = {n: s for n, s in sections.items() if n not in outlined}
    sites = list(call_sites(relocations))
    if relocations and not sites:
        raise ValueError("missing Rust call relocations")
    selected = shared_callees(body, outlined, sites)
    yield from midpoint({n: s for n, s in body.items() if n not in selected})
    yield from outlined
    yield from (n for n in body if n in selected)


def placement(objdump, member):
    headers = subprocess.check_output([objdump, "-h", str(member)], text=True)
    # Offsets are section-relative. Avoid dumping megabytes of debug relocations.
    sections = function_sizes(headers)
    stop = max(sections.values())
    relocations = subprocess.check_output(
        [objdump, "-r", f"--stop-address={stop}", str(member)], text=True)
    return sections_before_stubs(sections, relocations)
