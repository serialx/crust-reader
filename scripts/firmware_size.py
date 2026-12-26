#!/usr/bin/env python3
"""Attribute C3 image changes and enforce the integration image budget."""

import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
from contextlib import redirect_stdout
from dataclasses import dataclass, field
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys

from link_map import checked_map
from rust_size import normalize, output

ROOT = Path(__file__).resolve().parents[1]
SDK_LIBS = {Path(path).name for path in re.findall(
    r"=symlink://(freeink-sdk/\S+)", (ROOT / "platformio.ini").read_text())}
PROJECT_LIBS = {p.name for p in (ROOT / "lib").iterdir() if p.is_dir()}
RULES = ROOT / ".agents/rules/hardware-resources.md"


def budget(path=RULES):
    values = re.findall(r"budget, which is ([\d,]+) bytes", path.read_text())
    if len(values) != 1:
        raise ValueError("expected one image budget in " + str(path))
    return int(values[0].replace(",", ""))


def tool_prefix():
    name = "riscv32-esp-elf-"
    if shutil.which(name + "objdump"):
        return name
    home = Path(os.environ.get("PLATFORMIO_CORE_DIR", Path.home() / ".platformio"))
    return str(home / "packages/toolchain-riscv32-esp/bin" / name)


@dataclass
class Section:
    start: int
    size: int
    offset: int
    code: bool


def sections(prefix, elf):
    lines = output(prefix + "objdump", "-h", elf).splitlines()
    if not any("elf32-littleriscv" in line for line in lines):
        raise ValueError(f"{elf} requires a RISC-V ELF32 build")
    loaded, ram = {}, {}
    for line, flags in zip(lines, lines[1:]):
        fields = line.split()
        if len(fields) < 7 or not fields[0].isdigit():
            continue
        name, size, start, _, offset = fields[1:6]
        if name in (".dram0.data", ".dram0.bss", ".noinit"):
            ram[name] = int(size, 16)
        if "LOAD" in flags and int(size, 16):
            loaded[name] = Section(int(start, 16), int(size, 16), int(offset, 16), "CODE" in flags)
    if ".flash.text" not in loaded:
        raise ValueError(f"{elf} lacks .flash.text")
    return loaded, ram


def symbols(prefix, elf, loaded):
    # Prefer the largest alias, then the first name in lexical order.
    entries = defaultdict(list)
    heap = None
    for line in output(prefix + "objdump", "-t", "-C", elf).splitlines():
        if line.endswith(" _heap_start"):
            heap = int(line.split()[0], 16)
        match = re.match(r"^([0-9a-f]{8}) .{7} (\S+)\s+([0-9a-f]{8}) (.+)", line)
        if not match:
            continue
        address, section, size, name = match.groups()
        if section in loaded and int(size, 16):
            name = name.removeprefix(".hidden ")
            name = re.sub(r" \[clone [^]]+\]|\.(?:llvm|lto_priv|constprop|isra|part)\.\d+", "", name)
            name = re.sub(r"^OUTLINED_FUNCTION_\d+", "OUTLINED_FUNCTION", name)
            entries[section].append((int(address, 16), -int(size, 16), normalize(name)))
    if heap is None or not entries[".flash.text"]:
        raise ValueError(f"{elf} lacks symbols or _heap_start")
    return entries, heap


def map_ranges(path, loaded):
    # Input sections can wrap onto a second line. Ignore discarded inputs,
    # debug sections and the linker script's output-section summaries.
    ranges = defaultdict(list)
    section = None
    with path.open(errors="replace") as stream:
        for line in stream:
            if line.startswith("."):
                fields = line.split()
                section = fields[0]
                if section == ".flash.text" and len(fields) >= 3:
                    text = loaded[section]
                    if (int(fields[1], 16), int(fields[2], 16)) != (text.start, text.size):
                        raise ValueError(f"{path} has a different .flash.text extent")
                continue
            if section not in loaded:
                continue
            match = re.match(r"^ (\*fill\*|\.\S+)?\s+0x(\w+)\s+0x(\w+)\s*(.*)", line)
            if not match:
                continue
            kind, start, size, obj = match.groups()
            start, size = int(start, 16), int(size, 16)
            if size and (kind == "*fill*" or obj.endswith((".o", ".o)"))):
                ranges[section].append((start, start + size, "*fill*" if kind == "*fill*" else obj))
    if not ranges[".flash.text"]:
        raise ValueError(f"{path} lacks .flash.text inputs")
    return ranges


def calls(prefix, elf, loaded):
    """Collect direct calls and tail jumps. Resolve local jumps later by extent."""
    command = [prefix + "objdump", "-d"]
    for name, section in loaded.items():
        if section.code:
            command += ["-j", name]
    found = {}
    previous = None
    with subprocess.Popen(command + [elf], stdout=subprocess.PIPE, text=True, errors="replace") as proc:
        for line in proc.stdout:
            fields = line.rstrip().split("\t")
            if len(fields) != 4 or not fields[0].endswith(":"):
                continue
            pc, raw, op, args = fields
            if op == "auipc":
                previous = int(pc[:-1], 16)
                continue
            if op not in ("jal", "j", "jalr", "jr"):
                continue
            target = re.search(r"\b([0-9a-f]{8}) <", args)
            if not target:
                continue
            address = int(pc[:-1], 16)
            width = len(raw.strip()) // 2
            if op in ("jalr", "jr"):
                if previous != address - 4:
                    continue
                address, width = previous, width + 4
            found[address] = (width, int(target[1], 16), op in ("j", "jr"))
    if proc.returncode:
        raise ValueError(f"disassembly failed for {elf}")
    return found


def owner(name, source, obj):
    rust = re.search(r"\b(xp_\w+)(?:\[[0-9a-f]+\])?::([a-z_]\w*(?:::[a-z_]\w*(?=::[a-zA-Z_]))*)", name)
    if rust:
        return "Rust", "::".join(rust.groups())
    crate = re.search(r"crates/(xp-[^/]+)/src/(.+?)\.rs", source)
    if crate:
        return "Rust", crate[1].replace("-", "_") + "::" + crate[2].replace("/", "::")
    if "libxp_ffi.a" in obj or name.startswith(("xp_", "OUTLINED_FUNCTION")):
        return "Rust", "runtime or unresolved"
    library = re.search(r"/lib[0-9a-f]{3}/([^/]+)/", obj)
    if library and library[1] in SDK_LIBS:
        return "SDK", library[1]
    if "freeink-sdk/" in source or "freeink-sdk/" in obj:
        return "SDK", Path(source or obj).name
    if library and library[1] not in PROJECT_LIBS:
        return "Libraries", library[1]
    if re.search(r"/(?:packages|\.pio/libdeps)/|^/builds/", source) or "FrameworkArduino" in obj:
        return "Libraries", Path(source or obj).name
    if source.endswith((".cpp", ".cc", ".c", ".h", ".hpp")):
        return "C++", Path(source).name
    if "/src/" in obj or (library and library[1] in PROJECT_LIBS):
        return "C++", Path(obj).name.removesuffix(".o")
    if obj and "ltrans" not in obj:
        return "Libraries", Path(obj.split("(")[0]).name
    return "Unresolved", "linker or LTO"


def pieces(section, entries, ranges):
    """Partition one section, keeping anonymous input bytes and padding."""
    cursor = section.start
    end = cursor + section.size
    ranges = sorted(ranges)
    starts = [item[0] for item in ranges]
    for start, negative_size, name in sorted(entries) + [(end, 0, "")]:
        if start < cursor:
            continue
        if start - negative_size > end:
            raise ValueError(f"symbol outside section: {name}")
        while cursor < start:
            index = bisect_right(starts, cursor) - 1
            if index >= 0 and cursor < ranges[index][1]:
                _, stop, obj = ranges[index]
            else:
                stop = starts[index + 1] if index + 1 < len(starts) else end
                obj = ""
            stop = min(stop, start)
            yield cursor, stop, "", obj
            cursor = stop
        if negative_size:
            index = bisect_right(starts, start) - 1
            obj = ranges[index][2] if index >= 0 and start < ranges[index][1] else ""
            cursor = start - negative_size
            yield start, cursor, name, obj


def source_files(prefix, elf, addresses):
    if not addresses:
        return {}
    result = subprocess.run([prefix + "addr2line", "-e", elf], check=True, text=True,
                            input="".join(f"{a:x}\n" for a in addresses), stdout=subprocess.PIPE,
                            errors="replace")
    return {a: line.split(":")[0].replace("??", "")
            for a, line in zip(addresses, result.stdout.splitlines(), strict=True)}


@dataclass
class Symbol:
    size: int = 0
    calls: dict = field(default_factory=lambda: defaultdict(list))
    hashes: Counter = field(default_factory=Counter)


def position_delta(old, new):
    # Compare the same caller, target and kind. An extra call costs its
    # linked width. Pair equal lengths first when a target occurs repeatedly.
    total = 0
    for key in old.calls.keys() & new.calls.keys():
        before, after = Counter(old.calls[key]), Counter(new.calls[key])
        removed = sorted((before - after).elements())
        added = sorted((after - before).elements())
        total += sum(b - a for a, b in zip(removed, added))
    return total


def verify_image(binary, data):
    # Outside SCons git_branch prints a validation banner. Keep JSON clean.
    with redirect_stdout(None):
        from git_branch import loaded_digest, seal_image

    image = binary.read_bytes()
    if (image[:1] != b"\xe9" or image[32:36] != bytes.fromhex("3254cdab")
            or seal_image(image) != image):
        raise ValueError(f"{binary} has an invalid ESP image seal")
    # esp_app_desc_t starts at 32. project_name is at +48, app_elf_sha256 at +144.
    if image[80:112] == b"crust-check".ljust(32, b"\0"):
        from elftools.common.exceptions import ELFError

        try:
            digest = loaded_digest(BytesIO(data))
        except ELFError as error:
            raise ValueError(f"invalid check ELF: {error}") from error
    else:
        digest = hashlib.sha256(data).digest()
    if image[176:208] != digest:
        raise ValueError(f"{binary} has a different ELF digest")
    return len(image)


def inspect(elf, prefix):
    data = elf.read_bytes()
    image = verify_image(elf.with_suffix(".bin"), data)
    loaded, ram = sections(prefix, elf)
    entries, heap = symbols(prefix, elf, loaded)
    checked_map(elf, prefix=prefix)
    ranges = map_ranges(elf.with_suffix(".map"), loaded)
    jumps = calls(prefix, elf, loaded)
    pcs = sorted(jumps)
    names = {addr: name for values in entries.values() for addr, _, name in reversed(sorted(values))}
    # Native objects normally carry a file name in the map. Only LTO and
    # unmangled Rust exports need DWARF. Never query data as code addresses.
    spans = {label: list(pieces(section, entries[label], ranges[label]))
             for label, section in loaded.items()}
    addresses = [start for label, items in spans.items() if loaded[label].code
                 for start, _, name, obj in items
                 if name and ("ltrans" in obj or name.startswith("xp_") or not obj)]
    files = source_files(prefix, elf, sorted(addresses))
    rows = defaultdict(Symbol)
    padding = 0
    for label, section in loaded.items():
        for start, end, name, obj in spans[label]:
            if obj == "*fill*" and not name:
                padding += end - start
                continue
            group, module = owner(name, files.get(start, ""), obj)
            key = group, module, name or f"{label} (anonymous)"
            offset = section.offset + start - section.start
            body = data[offset:offset + end - start]
            row = rows[key]
            row.size += len(body)
            # Canonicalize inter-function jumps to a four-byte target token.
            # Keep branches inside the same routine as generated.
            if section.code:
                for pc in reversed(pcs[bisect_right(pcs, start - 1):bisect_right(pcs, end - 1)]):
                    width, target, tail = jumps[pc]
                    if start <= target < end or pc + width > end:
                        continue
                    dest = names.get(target, hex(target))
                    token = hashlib.blake2s(f"{tail} {dest}".encode(), digest_size=4).digest()
                    body = body[:pc-start] + token + body[pc-start+width:]
                    row.calls[dest, tail].append(width)
            row.hashes[hashlib.sha256(body).digest()] += 1
    stats = dict(image=image, ram=ram, static_ram=sum(ram.values()), heap_start=heap,
                 fill=padding, framing=image - sum(section.size for section in loaded.values()))
    return stats, rows


def compare(before, after):
    left, a = before
    right, b = after
    changes = []
    owners = defaultdict(Counter)
    modules = defaultdict(Counter)
    for key in sorted(a.keys() | b.keys()):
        group, module, name = key
        old, new = a.get(key, Symbol()), b.get(key, Symbol())
        raw = new.size - old.size
        position = position_delta(old, new)
        source = raw - position
        if not raw and not position and old.hashes == new.hashes:
            continue
        changes.append(dict(owner=group, module=module, name=name, before=old.size,
                            after=new.size, source=source, position=position))
        for totals in (owners[group], modules[f"{group} {module}"]):
            totals.update(source=source, position=position, raw=raw)
    alignment = sum(right[k] - left[k] for k in ("fill", "framing"))
    owners["Alignment and image framing"].update(source=0, position=alignment, raw=alignment)
    raw = right["image"] - left["image"]
    source = sum(r["source"] for r in changes)
    position = sum(r["position"] for r in owners.values())
    if source + position != raw:
        raise ValueError("incomplete image accounting")
    ranked = sorted(changes, key=lambda r: r["source"])
    return dict(before=left, after=right, raw=raw, source=source, position=position,
                owners=owners, modules=modules, changes=changes,
                growers=[r for r in reversed(ranked) if r["source"] > 0][:20],
                shrinkers=[r for r in ranked if r["source"] < 0][:20])


def print_report(result):
    for side in ("before", "after"):
        s = result[side]
        print(f"{side} image {s['image']} static RAM {s['static_ram']} {s['ram']} "
              f"_heap_start {s['heap_start']:#x}")
    print("source   position      raw   bytes")
    for table in ("owners", "modules"):
        for label, r in sorted(result[table].items()):
            print(f"{r['source']:+7} {r['position']:+10} {r['raw']:+8}   {label}")
        print()
    for table in ("growers", "shrinkers"):
        print(table)
        for r in result[table]:
            print(f"{r['source']:+7} {r['module']} {r['name']}")
    print("source {source:+d} position {position:+d} raw {raw:+d}".format(**result))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("budget")
    check.add_argument("image", type=Path)
    diff = commands.add_parser("compare", help="use sibling .map and .bin files for each ELF")
    diff.add_argument("base", type=Path)
    diff.add_argument("head", type=Path)
    diff.add_argument("--tool-prefix", default=tool_prefix())
    diff.add_argument("--json", action="store_true")
    args = parser.parse_args()
    try:
        if args.command == "budget":
            limit = budget()
            size = args.image.stat().st_size
            if not args.image.is_file() or not size:
                raise ValueError("expected a nonempty image")
            print(f"gh_release {size} bytes, budget {limit}, difference {size-limit:+d}")
            return int(size > limit)
        result = compare(inspect(args.base, args.tool_prefix), inspect(args.head, args.tool_prefix))
        if args.json:
            print(json.dumps(result, indent=2))
        else:
            print_report(result)
    except (ImportError, OSError, ValueError, struct.error, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    sys.exit(main())
