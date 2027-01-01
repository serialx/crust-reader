#!/usr/bin/env python3
"""Measure a C3, S3 or C61 build and, optionally, a boot log with a settled Home frame."""

import argparse
import json
from pathlib import Path
import re

from elftools.elf.elffile import ELFFile
from elftools.common.exceptions import ELFError


def memory(machine, bits, sections):
    if machine not in ("EM_RISCV", "EM_XTENSA") or bits != 32:
        raise ValueError("expected a RISC-V or Xtensa 32-bit firmware ELF")
    # C61 has unified RAM. It needs no dummy region to reserve the
    # instruction-RAM alias, so count the executable bytes themselves.
    board = ".rwdata_dummy" in sections or ".rwtext" in sections
    data = ["data", "bss"] if board else ["dram0.data", "dram0.bss"]
    if any("." + name not in sections for name in data):
        raise ValueError("missing static RAM sections")
    static = sum(sections.get("." + name, 0) for name in [*data, "noinit", "data.wifi", "boot_memo"])
    instructions = sections.get(".dram0.dummy")
    if board:
        instructions = sections.get(".rwdata_dummy")
        if instructions is None:
            instructions = sum(size for name, size in sections.items()
                               if name == ".trap" or name == ".rwtext" or name.startswith(".rwtext."))
    report = dict(static_ram=static, instruction_ram=instructions,
                  executor_stack=sections.get(".stack"), heap_region=sections.get(".heap"))
    if sections.get(".dram2_uninit"):
        report["reclaimed_heap"] = sections[".dram2_uninit"]
    return report


def sizes(folder):
    with (folder / "firmware.elf").open("rb") as src:
        elf = ELFFile(src)
        data = memory(elf["e_machine"], elf.elfclass,
                      {section.name: section["sh_size"] for section in elf.iter_sections()})
    with (folder / "firmware.bin").open("rb") as src:
        if src.read(1) != b"\xe9":
            raise ValueError("expected an Espressif image")
    return dict(image=(folder / "firmware.bin").stat().st_size, **data)


def marks(text):
    """Read only numbers, and reject incomplete boot or mixed-session logs."""
    home = re.search(r"\[FBF\] Home bands=\d+", text)
    if not home:
        raise ValueError("Home did not finish drawing")
    tail = text[home.end():]
    if "rst:0x" in tail:
        raise ValueError("supply a single boot")
    frame = tail.split("Entering activity:", 1)[0]
    memory = re.search(r"heap free=(\d+) largest=(\d+)|\[MEM\] Free: (\d+) bytes, [^\n]*?MaxAlloc: (\d+)", frame)
    if not memory:
        raise ValueError("no heap sample at Home")
    free, largest = [int(n) for n in memory.groups() if n is not None]
    if largest > free:
        raise ValueError("invalid heap sample")
    rows = re.findall(r"stack unused io=(\d+) application=(\d+) render=(\d+)", text)
    stacks = {task: min(map(int, values)) for task, values in zip(["io", "application", "render"], zip(*rows))}
    return dict(home_free=free, home_largest=largest, stack_unused=stacks or None)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    parser.add_argument("--log", type=Path, help="one serial log, from startup through the last measured paint")
    args = parser.parse_args()
    try:
        result = sizes(args.build)
        if args.log:
            result.update(marks(args.log.read_text(errors="replace")))
    except (OSError, ValueError, ELFError) as error:
        parser.error(str(error))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
