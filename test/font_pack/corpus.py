"""Read unshared fontconvert output independently of the build generator."""

import re
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FONTS = ROOT / "lib/EpdFont"
SOURCE = FONTS / "builtinFonts"


def array(source, tag):
    found = re.search(r"static const \w+ \w+" + tag + r"\[\d*\] = \{\n(.*?)^\};", source, re.M | re.S)
    return found[1] if found else ""


def rows(source, tag):
    groups = re.findall(r"\{\s*([0-9A-Fa-fx, -]+?)\s*\}", array(source, tag))
    return [tuple(int(n.strip(), 0) for n in row.split(",")) for row in groups]


def faces():
    names = re.findall(r"^#include <builtinFonts/(\w+)\.h>$", (SOURCE / "all.h").read_text(), re.M)
    assert len(names) == 21
    for name in names:
        source = (SOURCE / (name + ".h")).read_text(encoding="utf-8")
        bitmap = bytes(int(n, 16) for n in re.findall(r"0x([0-9A-Fa-f]{1,2})\b", array(source, "Bitmaps")))
        glyphs = rows(source, "Glyphs")
        intervals = rows(source, "Intervals")
        assert [i for a, b, k in intervals for i in range(k, k+b-a+1)] == list(range(len(glyphs)))
        yield name, bitmap, glyphs, rows(source, "Groups"), intervals


def pictures(bitmap, glyphs, groups):
    if not groups:
        for w, h, _, _, _, length, offset in glyphs:
            assert length == (w*h+7)//8 and offset + length <= len(bitmap)
            yield bitmap[offset:offset+length]
        return
    done = 0
    for off, size, unpacked, count, first in groups:
        data = zlib.decompress(bitmap[off:off+size], -15)
        assert first == done and len(data) == unpacked
        pos = logical = 0
        for w, h, _, _, _, length, offset in glyphs[first:first+count]:
            assert length == (w*h+3)//4 and offset == logical
            stride = (w+3)//4
            tight = 0
            for _ in range(h):
                row = int.from_bytes(data[pos:pos+stride], "big")
                tight = (tight << (2*w)) | (row >> (8*stride-2*w))
                pos += stride
            yield (tight << (8*length-2*w*h)).to_bytes(length, "big")
            logical += length
        assert pos == unpacked
        done += count
    assert done == len(glyphs)


def pack(fmt, records):
    return b"".join(struct.pack("<"+fmt, *row) for row in records)


def metadata(name):
    """Normalize scalar descriptor fields without native padding or addresses."""
    source = (SOURCE / (name + ".h")).read_text(encoding="utf-8")
    desc = re.search(r"static const EpdFontData \w+ = \{(.*?)^\};", source, re.S | re.M)[1]
    fields = re.sub(r"//[^\n]*", "", desc).split(",")
    return struct.pack("<IBiiHHHBBI", *(int(fields[i]) for i in (3, 4, 5, 6, 9, 21, 22, 23, 24, 26)))
