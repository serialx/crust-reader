#!/usr/bin/env python3
"""Compare two default check builds byte for byte, using the first file's layout."""

import argparse
from io import BytesIO
from pathlib import Path
import struct


def sections(data):
    if data.startswith(b"\x7fELF"):
        # PlatformIO already uses pyelftools to stamp the app descriptor.
        from elftools.common.exceptions import ELFError
        from elftools.elf.elffile import ELFFile

        try:
            elf = ELFFile(BytesIO(data))
            yield 0, elf["e_ehsize"], "ELF header"
            start = elf["e_shoff"]
            yield start, start + elf.num_sections() * elf["e_shentsize"], "section headers"
            for section in elf.iter_sections():
                if section["sh_type"] != "SHT_NOBITS" and section["sh_size"]:
                    start = section["sh_offset"]
                    yield start, start + section["sh_size"], section.name
        except ELFError as error:
            raise ValueError(f"invalid ELF: {error}") from error
        return

    # ESP application image. See esptool/bin_image.py, ESP32FirmwareImage.save.
    if len(data) < 24 or data[0] != 0xE9 or not data[1]:
        raise ValueError("expected a firmware ELF or ESP application BIN")
    yield 0, 24, "image header"
    pos = 24
    for index in range(data[1]):
        address, size = struct.unpack_from("<II", data, pos)
        yield pos, pos + 8, f"segment {index} header"
        pos += 8
        yield pos, pos + size, f"segment {index} at {address:#x}"
        pos += size
    checksum = pos | 15
    yield checksum, checksum + 1, "checksum"
    if data[23]:
        yield checksum + 1, checksum + 33, "image SHA-256"


def compare(before, after):
    # Layout is for diagnostics only. Include headers, gaps, padding and tails.
    layout = sorted(sections(before))
    if not layout or any(end > len(before) for _, end, _ in layout):
        raise ValueError("empty or truncated firmware layout")
    if before == after:
        print("identical firmware")
        return 0

    if len(before) != len(after):
        print(f"size: {len(before)} -> {len(after)} bytes")
    pos = 0
    for start, end, name in layout:
        if pos < start:
            report(before, after, pos, start, "headers or padding")
        report(before, after, start, end, name)
        pos = end
    report(before, after, pos, max(len(before), len(after)), "trailing data")
    return 1


def report(before, after, start, end, name):
    left, right = before[start:end], after[start:end]
    if left == right:
        return
    first = next((i for i, (a, b) in enumerate(zip(left, right)) if a != b),
                 min(len(left), len(right)))
    count = sum(a != b for a, b in zip(left, right)) + abs(len(left) - len(right))
    unit = "byte" if count == 1 else "bytes"
    print(f"{name}: {count} differing {unit}, first at +{first:#x} (file {start + first:#x})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    try:
        return compare(args.before.read_bytes(), args.after.read_bytes())
    except (OSError, ValueError, struct.error, ImportError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    raise SystemExit(main())
