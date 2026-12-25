"""Check that no shaper code can panic or abort, and list its stack frames.

Compiles rust/crates/xp-shape for the X3 and X4 (riscv32imc, optimised as in the firmware) and
reads the object file. Every function that the crate calls outside itself must be in ALLOWED.
A bounds check, an unwrap or a plain Vec::push would add a call to core::panicking or
alloc::alloc and fails here.

  python3 test/shape_diff/no_panic.py [--frames]   --frames: also print each stack frame
                                                 (needs the llvm-tools component)
"""
import argparse
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile

RUST = Path(__file__).resolve().parents[2] / 'rust'
TARGET = 'riscv32imc-unknown-none-elf'
ALLOWED = re.compile(
    r'mem(cpy|move|set|cmp)|_R\w*___rustc\d+___rust_(alloc|realloc|dealloc|no_alloc_shim_is_unstable_v2)|'
    # A search for the NUL, without a panic.
    r'_R\w*4core3ffi5c_strNt\w*4CStr20from_bytes_until_nul|'
    # Compiler helpers: 64-bit arithmetic and floats, which the C3 has no instructions for.
    r'__(ashl|ashr|lshr|mul|div|udiv|mod|umod)di3|'
    r'__(add|sub|mul|div)[sd]f3|__(lt|le|gt|ge|eq|ne|unord)[sd]f2|'
    r'__float(un)?[sd]i[sd]f|__fix(uns)?[sd]f[sd]i|__extendsfdf2|__truncdfsf2')


def run(*command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True, cwd=RUST,
                          env={**os.environ, 'RUSTC_BOOTSTRAP': '1'}).stdout


def symbols(obj):
    """Names of the functions a 32-bit little-endian ELF object defines, and of the symbols it lacks.

    Read here because the nm of the machine may not know RISC-V.
    """
    data = obj.read_bytes()
    assert data[:6] == b'\x7fELF\x01\x01', 'not a 32-bit little-endian ELF object'
    table, = struct.unpack_from('<I', data, 32)
    size, count = struct.unpack_from('<HH', data, 46)
    sections = [struct.unpack_from('<10I', data, table + i * size) for i in range(count)]
    defined, outside = [], []
    for section in sections:
        if section[1] != 2:  # SHT_SYMTAB
            continue
        strings = sections[section[6]][4]
        for at in range(section[4] + 16, section[4] + section[5], 16):
            name, _, _, info, _, index = struct.unpack_from('<IIIBBH', data, at)
            name = data[strings + name:data.index(b'\0', strings + name)].decode()
            if index == 0:
                outside.append(name)
            elif info & 15 == 2:  # STT_FUNC
                defined.append(name)
    return defined, sorted(outside)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--frames', action='store_true')
    parser.add_argument('--features', default='two-level-nesting')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        obj = Path(directory) / 'xp_shape.o'
        run('cargo', 'rustc', '--quiet', '--locked', '--offline', '--release', '-p', 'xp-shape', '--lib',
            '--features', args.features, '--target', TARGET, '--target-dir', directory + '/target',
            '--config', 'profile.release.lto=false', '--config', 'profile.release.codegen-units=1',
            '--', f'--emit=obj={obj}', '-Zemit-stack-sizes', '-Cpanic=abort')
        defined, outside = symbols(obj)
        if args.frames:
            tools = Path(run('rustc', '--print', 'target-libdir').strip()).parent / 'bin'
            frames = run(str(tools / 'llvm-readobj'), '--demangle', '--stack-sizes', str(obj))
            rows = re.findall(r'Functions: \[(.*)\]\s+Size: (0x[0-9A-Fa-f]+|\d+)', frames)
            for name, size in sorted(rows, key=lambda row: -int(row[1], 0)):
                print(f'{int(size, 0):6}  {name}')
    refused = [name for name in outside if not ALLOWED.fullmatch(name)]
    for name in refused:
        print(f'not allowed: {name}', file=sys.stderr)
    print(f'{len(defined)} functions, {len(outside)} calls outside the crate, {len(refused)} not allowed')
    # An empty object would pass without a check.
    return 1 if refused or len(defined) < 10 else 0


if __name__ == '__main__':
    sys.exit(main())
