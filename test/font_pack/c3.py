"""Inspect the relocated C3 read-only object without a board, SDK or firmware."""

import os
import struct
import subprocess

from corpus import FONTS, HERE, metadata, pack, pictures
from pool import unique

BASE = 0x10000


def verify(out, faces, faults):
    prefix = os.environ.get("RISCV_PREFIX", "riscv32-esp-elf-")
    linker = out / "probe.ld"
    linker.write_text("""
SECTIONS {
  . = 0x10000;
  .probe : { *(.rodata* .srodata* .data* .sdata*) }
  .init_array : { *(.init_array*) }
  ASSERT(SIZEOF(.init_array) == 0, "dynamic font initializer")
}
""")
    elf = out / "probe.elf"
    subprocess.run([prefix+"g++", "-std=c++20", "-march=rv32imc", "-mabi=ilp32", "-Os",
                    "-nostdlib", "-fno-exceptions", "-fno-rtti", "-I", out, "-I", FONTS,
                    "-T", linker, HERE/"descriptors.cpp", "-o", elf], check=True)
    subprocess.run([prefix+"objcopy", "-O", "binary", "-j", ".probe", elf, out/"c3.bin"], check=True)
    nm = subprocess.check_output([prefix+"nm", elf], text=True)
    symbols = {row[2]: int(row[0], 16) for line in nm.splitlines() if len(row := line.split()) == 3}
    addr = symbols["font_faces"]
    data = (out/"c3.bin").read_bytes()

    compare(data, addr, symbols["edge_faces"], faces)
    print("C3 descriptors, intervals, groups, records and blobs agree")
    if faults:
        changed = bytearray(data)
        ptr, = struct.unpack_from("<I", data, addr-BASE)
        changed[ptr-BASE+29] = 0
        try:
            compare(changed, addr, symbols["edge_faces"], faces)
        except AssertionError as error:
            assert str(error) == faces[0][0]
            print("caught C3 compact flag")
        else:
            raise AssertionError("C3 compact flag fault escaped")


def compare(data, addr, edges, faces):
    def read(ptr, n):
        assert BASE <= ptr <= BASE + len(data) - n
        return data[ptr-BASE:ptr-BASE+n]

    for i, (name, blob, glyphs, groups, intervals) in enumerate(faces):
        ptr, = struct.unpack("<I", read(addr+4*i, 4))
        desc = read(ptr, 120)
        bitmap, records, spans, count = struct.unpack_from("<IIII", desc)
        gp, n = struct.unpack_from("<IH", desc, 32)
        assert desc[28:30] == bytes([bool(groups), 1]) and n == len(groups), name
        assert desc[12:17]+desc[20:28]+desc[36:38]+desc[84:90]+desc[96:100] == metadata(name)
        assert count == len(intervals) and read(spans, count*12) == pack("III", intervals)
        if groups:
            assert read(gp, n*20) == pack("IIIHxxI", groups)
        else:
            # The frozen packer is independent of the product generator.
            raw = list(pictures(blob, glyphs, groups))
            blob, starts = unique(raw)
            glyphs = [(*row[:-1], start) for row, start in zip(glyphs, starts)]
            assert starts[-1] + len(raw[-1]) == len(blob)
            assert all(read(bitmap+off, len(pic)) == pic for off, pic in zip(starts, raw))
        compact = pack("BBHbbH", [(*r[:5], r[-1]) for r in glyphs])
        assert read(records, len(compact)) == compact, name
        assert read(bitmap, len(blob)) == blob, name
    for i in range(4):
        ptr, = struct.unpack("<I", read(edges+4*i, 4))
        desc = read(ptr, 120)
        assert desc[28:30] == bytes([i % 2, i < 2])
        base, = struct.unpack_from("<I", desc, 4)
        for j, width in enumerate((0, 1, 3, 4, 5, 63, 255)):
            per_byte = 4 if i % 2 else 8
            length = (width*3 + per_byte-1) // per_byte
            if i < 2:
                assert read(base+j*8, 8) == struct.pack("<BBHbbH", width, 3, 65535, -128, 127, j*200)
            else:
                assert read(base+j*16, 16) == struct.pack("<BBHhhHxxI", width, 3, 65535, -129, 128,
                                                         length, j*200 if j else 65536)
