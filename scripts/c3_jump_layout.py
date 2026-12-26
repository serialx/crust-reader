"""Keep the ESP32-C3 Rust calls within reach of RISC-V JAL."""
import re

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
    first = min(addr for addr, size in inputs if size)
    end = max(addr + size for addr, size in inputs if size)
    # Offsets are even, from -2^20 through 2^20 - 2. Use the last possible PC.
    spare = min(JAL_REACH - 2 - (max(jumps) - first), JAL_REACH - (end - 2 - min(jumps)))
    if spare < REACH_SLACK:
        raise ValueError(f"C3 Rust JAL slack {spare} B below {REACH_SLACK} B")
    return spare


def sections_before_stubs(headers):
    """Centre shared code while retaining compiler order within each group."""
    sections = [(name, int(size, 16)) for name, size in re.findall(
        r"^ *\d+ (\.text\.\S+) +([\da-f]+) ", headers, re.M)]
    if not sections:
        raise ValueError("missing Rust function sections")
    # LLVM numbers change with the build. Move the entire family together.
    family = ".text.OUTLINED_FUNCTION_"
    body = [(name, size) for name, size in sections if not name.startswith(family)]
    remaining = sum(size for _, size in body) // 2
    for name, size in body:
        if remaining <= 0:
            break
        yield name
        remaining -= size
    for name, _ in sections:
        if name.startswith(family):
            yield name
