import hashlib
import json
import re
import struct
import subprocess as sp
from pathlib import Path

import platform_names


class ConfigError(ValueError):
    pass


def require(condition, message):
    if not condition:
        raise ConfigError(message)


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def load_json(path):
    return json.loads(path.read_text())


def save_json(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n")


def _tool(prefix, name, *args):
    return sp.check_output([prefix + name, *map(str, args)], text=True, errors="replace")


def check_tools(prefix):
    """All five readers must understand the X3 ELF and come from matching GNU binutils."""
    version = None
    for name in ("objdump", "addr2line", "nm", "size", "readelf"):
        tool = prefix + name
        try:
            banner = _tool(prefix, name, "--version").partition("\n")[0]
            identity = "GNU " + name + " "
            require(banner.startswith(identity), f"{tool}: expected {identity.strip()}, got {banner!r}")
            release = banner[len(identity):]
            require(version is None or release == version,
                    f"{tool}: binutils version {release!r} differs from objdump {version!r}")
            version = release
            # readelf handles all targets and does not list BFD formats.
            if name != "readelf":
                require("elf32-littleriscv" in _tool(prefix, name, "--help").split(),
                        f"{tool}: expected RISC-V target elf32-littleriscv")
        except (OSError, sp.CalledProcessError) as error:
            raise ConfigError(f"Cannot run {tool}: {error}") from error


def _prefix(cfg, env):
    arch = cfg.raw("linked.env_arch")[env]
    return cfg.raw(f"toolchain.{arch}_prefix")


def _arch(cfg, env):
    return cfg.raw("linked.env_arch")[env]


def _patterns(value):
    return [name for name in value]


def _resolve_frame(name, frames):
    """Exact name, else one unique suffix, else one unique substring."""
    if name in frames:
        return name
    endings = [candidate for candidate in frames if candidate.endswith(name)]
    if len(endings) == 1:
        return endings[0]
    found = [candidate for candidate in frames if name in candidate]
    if len(found) == 1:
        return found[0]
    raise ConfigError(f"route step {name!r} does not resolve uniquely: {found[:4]}")


def post_action(words, uri, read_path, targets):
    """Resolve exactly one HTTP POST action by URI and its linked function pointer."""
    require(len(words) % 4 == 0, "truncated POST table")
    entries = [words[i:i+4] for i in range(0, len(words), 4)
               if words[i+1] == 3 and read_path(words[i]).startswith(uri.encode() + b"\0")]
    require(len(entries) == 1, f"ambiguous POST action for {uri}")
    entry = entries[0]
    require(entry[2] in targets, f"unknown POST action for {uri}")
    return entry, targets[entry[2]]


def bind_loaded_font(steps, index, painter, by_name, call_edge):
    """Charge the linked bodies between the page painter and loaded::ensure."""
    render = "xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"
    path = [painter, render]
    if not any(edge["name"] == steps[index] for edge in by_name[render]["calls"]):
        # The comparison image can keep page out of line between render and ensure.
        path.append("xp_core::page::render::page::<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>")
    path.append(steps[index])
    edges = [call_edge(a, b) for a, b in zip(path, path[1:])]
    steps[index-2:index] = path[1:-1]
    return edges


def insert_vector_check(chain, edges):
    """Mirror the measured two-hop vector check in the pinned route."""
    first, last = edges
    helper = first["callee"]["name"]
    require("::_M_check_len(" in helper and last["caller"] == helper, "mismatched vector helper")
    index = chain.index(first["caller"]) + 1
    require(chain[index] == last["callee"]["name"], "wrong vector error target")
    chain.insert(index, helper)


def _elf_words(data, address, count):
    phoff = struct.unpack_from("<I", data, 28)[0]
    phsize, phnum = struct.unpack_from("<HH", data, 42)
    for index in range(phnum):
        segment = struct.unpack_from("<IIIIIIII", data, phoff + index * phsize)
        if segment[0] == 1 and segment[2] <= address and address + 4 * count <= segment[2] + segment[4]:
            return list(struct.unpack_from("<" + str(count) + "I", data, segment[1] + address - segment[2]))
    return None


def inspect(cfg, env, directory):
    """Sections, symbols, leaf table, DWARF layouts and fixed frames for one image."""
    prefix = _prefix(cfg, env)
    arch = _arch(cfg, env)
    elf = directory / "firmware.elf"
    require(elf.is_file(), f"{elf}: missing")
    section_text = _tool(prefix, "size", "-A", elf)
    (directory / "sections.txt").write_text(section_text)
    symbols = _tool(prefix, "nm", "-S", "-C", elf)
    (directory / "symbols.txt").write_text(symbols)
    retired = cfg.raw("linked.retired_exports")
    hits = [name for name in retired if re.search(r"\b" + re.escape(name) + r"\b", symbols)]
    require(not hits, f"{env}: retired exports still present: {hits[:5]}")
    for forbidden in cfg.raw("linked.forbidden_symbol_patterns"):
        require(forbidden not in symbols, f"{env}: unexpected probe symbol {forbidden}")
    save_json(
        directory / "retired-symbol-absence.json",
        dict(retired_exports=retired, hits=hits, elf_sha256=digest(elf)),
    )
    probe = [
        line
        for line in symbols.splitlines()
        if any(
            token in line
            for token in cfg.raw(
                "linked.probe_tokens", ["rustEpubResources", "xp_app_render", "xp_ffi::app::APP"]
            )
        )
    ]
    (directory / "probe-symbols.txt").write_text("\n".join(probe) + "\n")
    sections = {}
    for line in section_text.splitlines():
        parts = line.split()
        if len(parts) >= 3 and parts[0].startswith("."):
            sections[parts[0]] = dict(size=int(parts[1]), address=int(parts[2]))
    table = None
    fields = cfg.raw("linked.fields")
    for line in probe:
        if line.endswith("::leaves"):
            address, size, kind, _ = line.split(None, 3)
            address, size = int(address, 16), int(size, 16)
            containers = [
                name
                for name, section in sections.items()
                if "dummy" not in name
                and section["address"] <= address
                and address + size <= section["address"] + section["size"]
            ]
            table = dict(address=hex(address), size=size, nm_type=kind, sections=containers)
    if table:
        require(table["size"] == 4 * fields, f"{env}: leaf table size {table['size']} != {4 * fields}")
        require(".flash.rodata" in table["sections"], f"{env}: leaf table not in rodata")
        leaves = _elf_words(elf.read_bytes(), int(table["address"], 16), fields)
        require(leaves and len(leaves) == fields, f"{env}: incomplete production leaf table")
        empty = {i for i, pointer in enumerate(leaves) if pointer == 0}
        require(empty == set(cfg.raw("linked.reserved_fields", {})), f"{env}: unexpected empty leaf slots {empty}")
        table["leaf_addresses"] = [hex(value) for value in leaves]
    save_json(
        directory / "table-placement.json",
        dict(
            table=table,
            data_bss=sum(sections.get(name, {}).get("size", 0) for name in (".dram0.data", ".dram0.bss")),
            noinit=sections.get(".noinit", {}).get("size", 0),
            table_required=True,
        ),
    )
    frames = _frames(cfg, prefix, elf, arch, directory)
    save_json(
        directory / "inspection.json",
        dict(
            arch=arch,
            elf_sha256=digest(elf),
            frames=frames,
            note="Fixed prologue observations only; indirect call-chain totals and actual unused "
            "stack require separate attribution.",
        ),
    )
    return sections, table, frames


def _frames(cfg, prefix, elf, arch, directory):
    # Every function is kept: a leaf or a route step may be any linked function.
    proc = _Disassembly(prefix, elf, arch)
    header = re.compile(r"^([0-9a-f]+) <(.+)>:$")
    address = name = None
    lines, frames, selected, raw = [], [], [], []
    while True:
        line = proc.stdout.readline()
        if not line:
            break
        match = header.match(line.rstrip())
        if match:
            if name is not None:
                selected.append(_frame_row(name, address, lines, frames))
                raw.extend(lines)
            address, name, lines, frames = match.group(1), match.group(2), [line], []
            continue
        if name is None:
            continue
        lines.append(line)
        found = re.search(r"\b(?:addi?|c\.addi16sp)\s+sp,\s*sp,\s*-(0x[0-9a-f]+|[0-9]+)", line)
        if found:
            frames.append(int(found.group(1), 0))
        found = re.search(r"\bentry\s+a1,\s*(0x[0-9a-f]+|[0-9]+)", line)
        if found:
            frames.append(int(found.group(1), 0))
    if name is not None:
        selected.append(_frame_row(name, address, lines, frames))
        raw.extend(lines)
    require(proc.wait() == 0, f"{elf}: objdump failed")
    (directory / "all-disassembly.txt").write_text("".join(raw))
    cfi = _tool(prefix, "readelf", "--debug-dump=frames-interp", elf)
    (directory / "frames-interp.txt").write_text(cfi)
    by_address = {int(row["address"], 16): row for row in selected}
    current = None
    for line in cfi.splitlines():
        match = re.search(r"FDE .*pc=([0-9a-f]+)\.\.([0-9a-f]+)", line)
        if match:
            current = by_address.get(int(match.group(1), 16))
            continue
        if current is not None:
            match = re.match(r"[0-9a-f]+\s+sp\+([0-9]+)\s", line)
            if match:
                current["dwarf_cfa_max"] = max(current.get("dwarf_cfa_max", 0), int(match.group(1)))
    for row in selected:
        row["fixed_frame"] = (
            row["entry_frame"] if arch == "s3" else row.get("dwarf_cfa_max", row["max_fixed_adjustment"])
        )
        row["method"] = (
            "Xtensa first-instruction entry"
            if arch == "s3"
            else "DWARF CFA maximum"
            if "dwarf_cfa_max" in row
            else "stack adjustment; verify multi-adjustment frames"
        )
    return selected


def _frame_row(name, address, lines, frames):
    entry = re.search(r"\bentry\s+a1,\s*(0x[0-9a-f]+|[0-9]+)", lines[1] if len(lines) > 1 else "")
    return dict(
        name=name,
        address=address,
        stack_adjustments=frames[:],
        max_fixed_adjustment=max(frames, default=0),
        entry_frame=int(entry.group(1), 0) if entry else 0,
    )


def _physical_table_leaf(cfg, directory, spec, field, address, frames, leaf_source):
    """Resolve an explicitly typed data pointer without treating it as a frame."""
    typename, symbol = spec["type"], spec["symbol"]
    require(
        re.search(
            r"\bconst\s+" + re.escape(typename) + r"\s*\*\s*" + re.escape(field) + r"\s*;", leaf_source
        ),
        f"{field}: physical-table pointer declaration differs",
    )
    header = cfg.build_path / spec["header"]
    raw = header.read_bytes()
    text = re.sub(r"/\*.*?\*/|//[^\n]*", "", raw.decode(), flags=re.S)
    match = re.search(
        r"typedef\s+struct\s+"
        + re.escape(typename)
        + r"\s*\{([^{}]*)\}\s*"
        + re.escape(typename)
        + r"\s*;",
        text,
        re.S,
    )
    require(match, f"{header}: missing named physical table {typename}")
    declarations = [item.strip() for item in match[1].split(";") if item.strip()]
    members = [re.search(r"\(\s*\*\s*(\w+)\s*\)", item) for item in declarations]
    require(members and all(members), f"{typename}: physical table contains a non-callable member")
    names = [item[1] for item in members]
    require(len(names) == len(set(names)), f"{typename}: duplicate member")
    size = 4 * len(names)
    symbols = [line.split(None, 3) for line in (directory / "symbols.txt").read_text().splitlines()]
    found = [row for row in symbols if len(row) == 4 and row[3] == symbol]
    require(
        len(found) == 1
        and int(found[0][0], 16) == int(address, 16)
        and int(found[0][1], 16) == size
        and found[0][2] in ("r", "R"),
        f"{field}: physical-table address/size/read-only symbol differs",
    )
    sections = [line.split() for line in (directory / "sections.txt").read_text().splitlines()]
    require(
        any(
            len(row) >= 3
            and row[0] == ".flash.rodata"
            and int(row[2]) <= int(address, 16)
            and int(address, 16) + size <= int(row[2]) + int(row[1])
            for row in sections
        ),
        f"{field}: physical table is not in flash rodata",
    )
    words = _elf_words((directory / "firmware.elf").read_bytes(), int(address, 16), len(names))
    require(words and 0 not in words, f"{field}: incomplete physical table")
    records = []
    for index, (name, pointer) in enumerate(zip(names, words)):
        frame = frames.get(pointer)
        require(frame, f"{field}.{name}: pointer {hex(pointer)} is not a linked function")
        records.append(
            dict(
                index=index,
                field=name,
                address=hex(pointer),
                function=frame["name"],
                fixed_frame=frame["fixed_frame"],
                frame_method=frame["method"],
            )
        )
    return dict(
        kind="physical_table",
        type=typename,
        symbol=symbol,
        table_bytes=size,
        header_sha256=hashlib.sha256(raw).hexdigest(),
        members=records,
    )


def map_leaves(cfg, directory, fields):
    """One record per production leaf field: the linked function it calls."""
    header = cfg.build_path / cfg.raw("linked.leaf_header")
    macro = cfg.raw("linked.leaf_macro")
    source = header.read_text()
    names = [
        (int(index), name) for name, index in re.findall(r"^" + macro + r"\((\w+), (\d+)\);", source, re.M)
    ]
    require(
        [index for index, _ in names] == list(range(fields)),
        f"{header}: leaf offsets are not 0..{fields - 1}",
    )
    placement = load_json(directory / "table-placement.json")["table"]
    inspection = load_json(directory / "inspection.json")
    frames = {int(row["address"], 16): row for row in inspection["frames"]}
    if "leaf_addresses" not in placement:
        raise ConfigError(f"{directory}: no leaf addresses")
    require(len(placement["leaf_addresses"]) == len(names), "leaf table/field count differ")
    physical_tables = cfg.raw("linked.physical_tables", {})
    require(
        set(physical_tables) <= {name for _, name in names}, "configured physical table is not an EPUB leaf"
    )
    records = []
    reserved = cfg.raw("linked.reserved_fields", {})
    for (index, name), address in zip(names, placement["leaf_addresses"]):
        if index in reserved:
            require(name == reserved[index] and int(address, 16) == 0, f"invalid reserved slot {index}: {name}")
            records.append(dict(index=index, field=name, address=address, reserved=True))
            continue
        if name in physical_tables:
            record = _physical_table_leaf(
                cfg, directory, physical_tables[name], name, address, frames, source
            )
            records.append(dict(index=index, field=name, address=address, **record))
            continue
        frame = frames.get(int(address, 16))
        require(frame, f"{directory}: leaf {name} at {address} is not a selected frame")
        records.append(
            dict(
                index=index,
                field=name,
                address=address,
                function=frame["name"],
                fixed_frame=frame["fixed_frame"],
                frame_method=frame["method"],
            )
        )
    save_json(
        directory / "linked-epub-leaves.json",
        dict(
            elf_sha256=inspection["elf_sha256"],
            header_sha256=hashlib.sha256(source.encode()).hexdigest(),
            table_address=placement["address"],
            table_bytes=placement["size"],
            leaves=records,
        ),
    )
    return records


def declared_leaf(leaves, field):
    """map_leaves emits one row per declared word, including reserved fields."""
    (position, row), = [(i, r) for i, r in enumerate(leaves) if r["field"] == field]
    require(row["index"] == position, f"{field}: slot does not match declared position {position}")
    return row


def resolved_calls(directory):
    """Direct calls and S3 literal-pool call targets per selected frame."""
    inspection = load_json(directory / "inspection.json")
    frames = {int(row["address"], 16): row for row in inspection["frames"]}
    data = (directory / "firmware.elf").read_bytes()
    phoff = struct.unpack_from("<I", data, 28)[0]
    phsize, phnum = struct.unpack_from("<HH", data, 42)
    segments = []
    for index in range(phnum):
        values = struct.unpack_from("<IIIIIIII", data, phoff + index * phsize)
        if values[0] == 1:
            segments.append((values[2], values[1], values[4]))

    def word(address):
        for start, offset, size in segments:
            if start <= address and address + 4 <= start + size:
                return struct.unpack_from("<I", data, offset + address - start)[0]
        return None

    rows = []
    for block in re.split(r"\n(?=[0-9a-f]+ <)", (directory / "all-disassembly.txt").read_text()):
        lines = block.splitlines()
        if not lines:
            continue
        head = re.match(r"([0-9a-f]+) <(.+)>:", lines[0])
        if not head or int(head[1], 16) not in frames:
            continue
        address = int(head[1], 16)
        frame = frames[address]
        calls, registers = [], {}
        for line in lines[1:]:
            instruction = re.match(r"\s*([0-9a-f]+):\s+[0-9a-f]+\s+([a-z0-9.]+)\s*(.*)", line)
            if not instruction:
                continue
            pc, op, arguments = instruction.groups()
            if op == "l32r":
                match = re.match(r"(a\d+),\s*([0-9a-f]+)", arguments)
                if match:
                    registers[match[1]] = word(int(match[2], 16))
            if op.startswith("call") or op in ("jal", "jalr"):
                direct = re.search(r"(?:#\s*)?([0-9a-f]{8}) <([^>]+)>", arguments)
                target = (
                    int(direct[1], 16)
                    if direct
                    else registers.get(arguments.strip())
                    if op.startswith("callx")
                    else None
                )
                callee = frames.get(target, {})
                calls.append(
                    dict(
                        pc=pc,
                        op=op,
                        target=hex(target) if target is not None else None,
                        name=callee.get("name", direct[2] if direct else "indirect"),
                        frame=callee.get("fixed_frame"),
                    )
                )
                if op.startswith("call"):
                    for register in list(registers):
                        if int(register[1:]) >= 8:
                            registers.pop(register, None)
            elif op not in ("l32r", "s32i", "s32i.n", "s16i", "s8i", "j", "jx") and not op.startswith(
                ("b", "ret")
            ):
                dest = re.match(r"(a\d+),", arguments)
                if dest:
                    registers.pop(dest[1], None)
        rows.append(
            dict(
                name=frame["name"],
                address=frame["address"],
                frame=frame["fixed_frame"],
                method=frame["method"],
                adjustments=frame["stack_adjustments"],
                calls=calls,
            )
        )
    with (directory / "resolved-calls.jsonl").open("w") as out:
        for row in rows:
            out.write(json.dumps(row) + "\n")
    return rows


def _per_env(cfg, key, env):
    value = cfg.raw(key)
    target = value[env] if isinstance(value, dict) else value
    return Path(target) if isinstance(target, str) else target


def _route_table(cfg, env):
    source = _per_env(cfg, "linked.routes_source", env)
    document = load_json(source)
    require("routes" in document, f"{source}: no routes table")
    return source, document["routes"]


def aliases(directory, frames):
    """Only accept a folded name if nm gives it one unambiguous text address."""
    symbols = {}
    for line in (directory / "symbols.txt").read_text().splitlines():
        symbol = re.fullmatch(r"([0-9a-f]+) [0-9a-f]+ [tTwW] (.+)", line)
        if symbol:
            symbols.setdefault(symbol[2], set()).add(int(symbol[1], 16))
    addresses = {int(row["address"], 16): row["name"] for row in frames}
    names = set(addresses.values())
    return {name: addresses[pc] for name, pcs in symbols.items() if len(pcs) == 1
            for pc in pcs if pc in addresses and name not in names}


# Match objdump's named calls, including jalr t0,t0 for a zero displacement.
# outlined_call separately proves the address of a linked return through t0.
OUTLINED_LINK = re.compile(
    r"\b(?:jal\s+t0,|jalr\s+t0,(?:-?\d+\(t0\)|t0) # )[0-9a-f]+ <(OUTLINED_FUNCTION_\d+)>$", re.M
)


def outlined_call(body, address):
    """Prove the outlined return through t0 has a matching link at the caller."""
    if re.search(r"\bjal\s+t0," + address + r" <", body):
        return True
    # objdump prints jalr t0,t0 when the low displacement is zero.
    pair = (r"([0-9a-f]+):\s+[0-9a-f]+\s+auipc\s+t0,0x([0-9a-f]+)\n"
            r"([0-9a-f]+):\s+[0-9a-f]+\s+jalr\s+t0,(?:(-?\d+)\(t0\)|t0) # " + address + r" <")
    for pc, high, link, low in re.findall(pair, body):
        base = int(pc, 16)
        target = (base + (int(high, 16) << 12) + int(low or 0)) & 0xfffffffe
        if int(link, 16) == base + 4 and target == int(address, 16):
            return True
    return False


def outlined_tail(body):
    """Identify a function consisting only of a jump to a shared body."""
    target = r"([0-9a-f]+) <(OUTLINED_FUNCTION_\d+)>"
    prefix = r"[0-9a-f]+:\s+[0-9a-f]+\s+"
    jump = re.fullmatch(prefix + r"j\s+" + target, body.strip())
    if jump:
        return jump.groups()
    pair = re.fullmatch(
        prefix + r"auipc\s+(\w+),0x[0-9a-f]+\s*\n" +
        prefix + r"(?:jr|jalr)\s+(?:zero,)?-?\d+\(\1\) # " + target, body.strip())
    return pair.groups()[1:] if pair else None


def helper_path(caller, callee, graph, frames):
    """Choose the largest linked one-hop alternative when an edge was split."""
    paths = ([middle] for middle in graph.get(caller, ())
             if middle not in (caller, callee) and callee in graph.get(middle, ()))
    return max(paths, key=lambda path: (frames[path[0]]["fixed_frame"], path), default=[])


def outlined_path(caller, callee, graph, frames):
    """Count the largest physical path through shared LLVM bodies, including tails."""
    def visit(node, seen):
        require(node not in seen, f"recursive outlined body {node}")
        for child in graph.get(node, ()):
            if child == callee:
                yield []
            elif child.startswith("OUTLINED_FUNCTION_"):
                for rest in visit(child, seen | {node}):
                    yield [child, *rest]
    return max(visit(caller, set()), default=[],
               key=lambda path: (sum(frames[n]["fixed_frame"] for n in path), len(path), path))


def routes(cfg, directory, inspection, leaves, calls, wifi=None):
    """Resolve the curated route table in this image and audit every edge."""
    source, table = _route_table(cfg, directory.name)
    if wifi:
        require(not wifi.keys() & table.keys(), "duplicate Wi-Fi route")
        table.update({k: dict(segments=v) for k, v in wifi.items()})
    frames = {}
    for row in inspection["frames"]:
        if row["name"] not in frames or row["fixed_frame"] > frames[row["name"]]["fixed_frame"]:
            frames[row["name"]] = row
    audit_source = (
        _per_env(cfg, "linked.attestations_source", directory.name)
        if cfg.raw("linked.attestations_source", None)
        else None
    )
    attestations = {}
    if audit_source:
        document = load_json(audit_source)
        for edge in document.get("edges", []):
            if edge.get("kind") and edge.get("caller") and edge.get("callee"):
                # A curated attestation carries its source, or the prior
                # evidence record that qualified it. Either is accepted data.
                if edge.get("source") or edge.get("prior"):
                    attestations[(edge["caller"], edge["callee"])] = edge
    call_index = {}
    for fn in calls:
        call_index.setdefault(fn["name"], []).extend(fn["calls"])
    by_address = {int(row["address"], 16): row["name"] for row in inspection["frames"]}
    tails, tail_lines, indirect = {}, {}, {}
    for block in re.split(r"\n(?=[0-9a-f]+ <)", (directory / "all-disassembly.txt").read_text()):
        lines = block.splitlines()
        head = re.match(r"([0-9a-f]+) <(.+)>:", lines[0]) if lines else None
        if not head:
            continue
        for index, line in enumerate(lines[1:], 1):
            if "OUTLINED_FUNCTION_" in line and "jalr" in line:
                pair = "\n".join(lines[index-1:index+1])
                outline = outlined_tail(pair)
                if outline:
                    address, name = outline
                    require(by_address.get(int(address, 16)) == name, f"unknown shared body {name}")
                    tails.setdefault(head[2], set()).add(name)
                    tail_lines.setdefault((head[2], name), []).append(pair)
            if re.search(r"\b(?:jalr|jr)\s+(?!ra\b|t0\b)\w+$", line):
                indirect.setdefault(head[2], []).append(line.strip())
            if not re.search(r"\b(j|jr|jx)\b", line):
                continue
            target = re.search(r"(?:#\s*)?([0-9a-f]{8}) <", line)
            if target and int(target[1], 16) in by_address:
                callee = by_address[int(target[1], 16)]
                tails.setdefault(head[2], set()).add(callee)
                tail_lines.setdefault((head[2], callee), []).append(line.strip())
    folded = aliases(directory, inspection["frames"])
    graph = {name: set(tails.get(name, ())) for name in frames}
    for fn in calls:
        for edge in fn["calls"]:
            if edge["target"] and int(edge["target"], 16) in by_address:
                graph[fn["name"]].add(by_address[int(edge["target"], 16)])
    # Checked intermediates are alternatives for *specific* pairs. No
    # unrestricted path search. Every step still needs a linked edge.
    helpers = {(a, b): [list(map(platform_names.current, path)) for path in paths]
               for a, b, paths in load_json(Path(__file__).parent / "data/linked-helpers.json")}
    dispatches = load_json(Path(__file__).parent / "data/dispatch.json")
    callbacks = {}
    for a, b, path in load_json(Path(__file__).parent / "data/callback-helpers.json"):
        callbacks.setdefault((a, b), []).append(path)

    def dispatch(node, seen=()):
        require(node not in seen, f"recursive shared dispatch {node}")
        if node in indirect:
            yield []
        for child in graph.get(node, ()):
            if child.startswith("OUTLINED_FUNCTION_"):
                for rest in dispatch(child, (*seen, node)):
                    yield [child, *rest]

    def charge(path):
        return sum(frames[x]["fixed_frame"] for x in path), len(path), path

    def direct_path(a, b, middle):
        path = []
        for x, y in zip([a, *middle], [*middle, b]):
            bodies = outlined_path(x, y, graph, frames)
            if not bodies and y not in graph.get(x, ()):
                return None
            path.extend(bodies)
            path.append(y)
        return path

    def expand(names):
        expanded = names[:1]
        for a, b in zip(names, names[1:]):
            options = [path for mid in [[], *helpers.get((a, b), [])]
                       if (path := direct_path(a, b, mid)) is not None]
            if options:
                expanded.extend(max(options, key=charge))
                continue
            attested = attestations.get((a, b))
            if not attested:
                expanded.extend(helper_path(a, b, graph, frames))
            if attested:
                alternatives = []
                for mid in [[], *callbacks.get((a, b), [])]:
                    site = mid[-1] if mid else a
                    prefix = direct_path(a, site, mid[:-1]) if mid else []
                    if prefix is not None:
                        alternatives.extend(prefix + branch for branch in dispatch(site))
                via = max(alternatives, default=[], key=charge)
                if via:
                    attestations[via[-1], b] = dict(attested, via=a)
                    expanded.extend(via)
            expanded.append(b)
        return expanded

    selected = {}
    for label, row in table.items():
        patterns = row["segments"] if "segments" in row else [frame["name"] for frame in row["frames"]]
        chain = []
        names = [_resolve_frame(folded.get(pattern, pattern), frames) for pattern in patterns]
        # Keep separately charged allowances out of the caller/callee proof.
        extra = [_resolve_frame(folded.get(n, n), frames) for n in row.get("allowance", [])]
        expanded = expand(names)
        extra = expand(extra)
        for name in expanded + extra:
            chain.append(
                dict(name=name, address=frames[name]["address"], frame=frames[name]["fixed_frame"])
            )
        selected[label] = dict(
            task=row.get("task", "render"),
            total=sum(item["frame"] for item in chain),
            frames=chain,
            allowance=len(extra),
            notes=row.get("notes", ""),
            edge_review_pending=False,
        )
    edges, unresolved = {}, []
    for label, route in selected.items():
        names = [item["name"] for item in route["frames"]]
        for index, (caller, callee) in enumerate(zip(names, names[1:]), 1):
            if route["allowance"] and index == len(names) - route["allowance"]:
                continue
            edges.setdefault((caller, callee), []).append(label)
    rows = []
    for (caller, callee), labels in edges.items():
        found = [
            call
            for call in call_index.get(caller, [])
            if call.get("target") is not None
            and by_address.get(int(call["target"], 16)) == callee
        ]
        row = dict(
            caller=caller,
            callee=callee,
            routes=labels,
            calls=found,
            tails=tail_lines.get((caller, callee), []),
        )
        attested = attestations.get((caller, callee))
        if found or callee in tails.get(caller, set()):
            row["kind"] = "current linked call/tail; full frames conservatively charged"
        elif (attested and caller in indirect and
              attested.get("logical_target", callee) in dispatches.get(attested.get("via", caller), {}).get("targets", [])):
            row["source_anchor"] = dispatches[attested.get("via", caller)]["source"]
            row["sites"] = indirect[caller]
            row["kind"] = attested["kind"]
            for key in ("source", "mechanism", "prior", "via"):
                if attested.get(key):
                    row[key] = attested[key]
        else:
            row["kind"] = "unresolved"
            unresolved.append(dict(caller=caller, callee=callee, routes=labels))
        rows.append(row)
    if wifi:
        save_json(directory / "wifi-prefixes.json",
                  dict(elf_sha256=inspection["elf_sha256"], routes={k: selected.pop(k) for k in wifi}))
    for row in selected.values():
        row["edge_review_pending"] = bool(unresolved)
    save_json(
        directory / "selected-production-chains.json",
        dict(
            elf_sha256=inspection["elf_sha256"],
            routes=selected,
            source=str(source),
            scope="Selected production routes; each edge linked or attested in the config. "
            "Not an exhaustive call graph or a runtime watermark.",
        ),
    )
    save_json(
        directory / "selected-edge-audit.json",
        dict(
            elf_sha256=inspection["elf_sha256"],
            edges=rows,
            unresolved=unresolved,
            attested=sum(1 for row in rows if row.get("source") or row.get("prior")),
        ),
    )
    require(not unresolved, f"{directory}: unresolved route edges: {unresolved[:3]}")
    return selected, rows


def _listing(plain, no_aliases):
    """Keep the plain listing except where mv hides the target of an address load.

    Index only the labelled zero adds by address. The two listings can have different headers.
    """
    add = re.compile(r"\s*([0-9a-f]+):\s+([0-9a-f]+)\s+addi\s+(\w+),\3,0\s+#\s+[0-9a-f]+(?: <.+>)?\s*")
    move = re.compile(r"\s*([0-9a-f]+):\s+([0-9a-f]{8})\s+mv\s+(\w+),\3\s*")
    targets = {}
    for line in no_aliases:
        if "#" in line and (match := add.fullmatch(line)):
            targets[int(match[1], 16)] = match
    for line in plain:
        if "mv" in line and (alias := move.fullmatch(line)):
            target = targets.get(int(alias[1], 16))
            if target and target[3] == alias[3]:
                require(alias.group(1, 2) == target.group(1, 2),
                        f"objdump listings disagree: {alias[1]} {alias[2]} and {target[1]} {target[2]}")
                line = target.string
        yield line


class _Disassembly:
    """Read plain objdump output and keep targets that RISC-V aliases hide.

    Xtensa needs only the plain listing.
    """

    def __init__(self, prefix, elf, arch):
        self.stdout = self
        self.lines = self._read([prefix + "objdump", "-d", "-C"], str(elf), arch)

    def _read(self, command, elf, arch):
        with sp.Popen([*command, elf], stdout=sp.PIPE, text=True) as self.plain:
            if arch == "s3":
                yield from self.plain.stdout
            else:
                with sp.Popen([*command, "-M", "no-aliases", elf], stdout=sp.PIPE, text=True) as expanded:
                    yield from _listing(self.plain.stdout, expanded.stdout)
                require(expanded.returncode == 0, f"{elf}: objdump -M no-aliases failed")

    def readline(self):
        return next(self.lines, "")

    def wait(self):
        return self.plain.wait()
