#!/usr/bin/env python3
"""Supply the product's C3 section order to the toolchain's rust-lld."""
import os
from pathlib import Path
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "scripts"))
from c3_jump_layout import placement


def inputs(args):
    for arg in args:
        if arg.startswith("@"):
            yield from shlex.split(Path(arg[1:]).read_text())
        else:
            yield arg


def main():
    # The fat LTO object exists only during the link. LLD orders by symbol,
    # so use a function from each section, even shared sections like .text.xp_line.
    args = sys.argv[1:]
    member, = [arg for arg in inputs(args) if arg.endswith(".rcgu.o") and "-cgu." in arg]
    objdump = Path.home() / "pio-slots/slot-hybrid/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-objdump"
    symbols = {}
    for line in subprocess.check_output([objdump, "-t", member], text=True).splitlines():
        fields = line.split()
        if len(fields) >= 6 and fields[2] == "F":
            symbols.setdefault(fields[3], fields[-1])
    order = Path(os.getenv("CRUST_NATIVE", HERE.parent / "target/native")) / "rust-order.txt"
    names = [symbols.get(s, s.removeprefix(".text.").removeprefix("unlikely."))
             for s in placement(objdump, member)]
    order.write_text("".join(name + "\n" for name in names))
    # rustc puts its own rust-lld on PATH. Some ordered functions will be
    # discarded by section GC, which would otherwise warn for each one.
    os.execvp("rust-lld", ["rust-lld", *args, f"--symbol-ordering-file={order}", "--no-warn-symbol-ordering"])


if __name__ == "__main__":
    main()
