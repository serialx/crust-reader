#!/usr/bin/env python3
"""Compare whole firmware files byte for byte, or use --loaded for ELF images.

Loaded equality covers the entry point, allocated sections and load segments
in each ELF's own layout. Other section differences are informational.
"""

import argparse
from io import BytesIO
from itertools import zip_longest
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


def loaded_image(data):
    from elftools.common.exceptions import ELFError
    from elftools.elf.constants import SH_FLAGS
    from elftools.elf.elffile import ELFFile

    def payload(start, size):
        if start + size > len(data):
            raise ValueError("truncated ELF data")
        return data[start:start + size]

    allocated, other, loads = {}, {}, []
    try:
        elf = ELFFile(BytesIO(data))
        for section in elf.iter_sections():
            if section["sh_type"] == "SHT_NULL":
                continue
            flags = section["sh_flags"]
            size = section["sh_size"]
            fields = dict(address=section["sh_addr"], size=size)
            if section["sh_type"] != "SHT_NOBITS":
                fields.update(type=section["sh_type"], flags=flags, alignment=section["sh_addralign"],
                              data=payload(section["sh_offset"], size))
            group = allocated if flags & SH_FLAGS.SHF_ALLOC else other
            # ELF permits repeated names. Keep every occurrence.
            group.setdefault(section.name, []).append(fields)
        for segment in elf.iter_segments(type="PT_LOAD"):
            fields = dict(segment.header)
            if fields["p_filesz"] > fields["p_memsz"]:
                raise ValueError("invalid ELF load segment size")
            fields["data"] = payload(fields.pop("p_offset"), fields["p_filesz"])
            loads.append(fields)
        if not allocated and not loads:
            raise ValueError("ELF has no allocated sections or load segments")
        return elf["e_entry"], allocated, loads, other
    except (ELFError, IndexError, KeyError, AssertionError) as error:
        raise ValueError(f"invalid ELF: {error}") from error


def compare_loaded(before, after):
    entry, sections, loads, other = loaded_image(before)
    new_entry, new_sections, new_loads, new_other = loaded_image(after)
    differences = []
    if entry != new_entry:
        differences.append(f"entry point: {entry:#x} -> {new_entry:#x}")

    def check(label, left, right):
        if left is None:
            differences.append(f"{label}: added")
        elif right is None:
            differences.append(f"{label}: removed")
        elif left != right:
            changed = [k for k in sorted(left.keys() | right.keys()) if left.get(k) != right.get(k)]
            differences.append(f"{label}: changed {', '.join(changed)}")

    for name in sorted(sections.keys() | new_sections.keys()):
        left, right = sections.get(name, []), new_sections.get(name, [])
        for index, pair in enumerate(zip_longest(left, right)):
            check(name if max(len(left), len(right)) == 1 else f"{name} [{index}]", *pair)
    for index, pair in enumerate(zip_longest(loads, new_loads)):
        check(f"PT_LOAD {index}", *pair)
    if differences:
        print(*differences, sep="\n")
        return 1
    changed = sorted(name for name in other.keys() | new_other.keys() if other.get(name) != new_other.get(name))
    print("identical loaded image")
    print("outside loaded image:", ", ".join(changed) or "none")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--loaded", action="store_true",
                        help="compare two ELFs by loaded contents and list other differences")
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    try:
        compare_files = compare_loaded if args.loaded else compare
        return compare_files(args.before.read_bytes(), args.after.read_bytes())
    except (OSError, ValueError, struct.error, ImportError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    raise SystemExit(main())
