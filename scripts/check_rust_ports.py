#!/usr/bin/env python3
"""Check native section references below Rust ports, using the linked image."""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
from bisect import bisect_right
from collections import Counter, defaultdict, deque
from functools import lru_cache
from pathlib import Path

HERE = Path(__file__).resolve().parent
OWNERS = {
    "inherited": {
        "R1",
        "R1b",
        "R1c",
        "R2",
        "R2b",
        "R3a",
        "R3b",
        "R4",
        "R-RELAY",
        "R-RUNTIME",
    },
    "deferred": {
        "R5", "R6", "R7", "NONREADER", "RUNTIME-SHOT", "RUNTIME-SLEEP", "SET-OWN", "THEME-CHROME"
    },
}


def policy(path, result=None, *, features=(), comparison=False):
    if result is None:
        result = defaultdict(dict)
    for number, line in enumerate(path.read_text().splitlines(), 1):
        value, _, reason = line.partition("#")
        words = value.split()
        if not words:
            continue
        kind, key, *rest = words
        if comparison:
            if kind in OWNERS or (kind == "release-only" and rest):
                raise ValueError(f"{path}:{number}: invalid comparison contract")
            if kind == "release-rustslot":
                if len(rest) != 1:
                    raise ValueError(f"{path}:{number}: expected a release-rustslot target")
                key, rest = (key, rest[0]), []
            if kind == "release-slot":
                if not key.startswith("_ZTV") or len(rest) != 1 or not rest[0].isdigit():
                    raise ValueError(f"{path}:{number}: expected release-slot vtable index")
                key, rest = (key, rest[0]), []
        if kind == "owned":
            if len(rest) != 2:
                raise ValueError(f"{path}:{number}: expected owned root target owner")
            key, rest = (key, rest[0]), rest[1:]
        if (
            kind
            not in {
                "table",
                "physical",
                "owned",
                "callback",
                "import",
                "patch",
                "reserved",
                "dispatch",
                "rustfill",
                "rustslot",
                *({"release-only", "release-slot", "release-rustslot"} if comparison else ()),
                *OWNERS,
            }
            or key in result[kind]
        ):
            raise ValueError(f"{path}:{number}: unknown or duplicate policy entry")
        if kind in OWNERS and (len(rest) != 1 or rest[0] not in OWNERS[kind]):
            raise ValueError(f"{path}:{number}: unknown owner")
        if not reason.strip():
            raise ValueError(f"{path}:{number}: missing reason")
        if kind == "import" and rest:
            if rest == ["debug-log"] and not comparison:
                result["debug-log"][key] = []
            elif rest != ["ssd1677-resident"]:
                raise ValueError(f"{path}:{number}: unknown conditional import feature")
            elif rest[0] not in features:
                continue
            rest = []
        result[kind][key] = rest
    return result


def configure_log_imports(config, build):
    """Use the same effective log level as the linked Rust archive."""
    if not config["debug-log"]:
        return None
    level = (build / "rust/xp-log-level").read_text().strip()
    if level not in ("off", "0", "1", "2"):
        raise ValueError("invalid Rust log level report")
    if level != "2":
        for name in config["debug-log"]:
            del config["import"][name]
    return level


def comparison_policy(path, config, imports, exports):
    """Remove only contracts of explicitly compiled-out direct imports and Rust slots."""
    release = set(config["import"])
    policy(path, config, comparison=True)
    excluded = set(config["release-only"])
    if unknown := excluded - release:
        raise ValueError(f"unknown release-only imports: {sorted(unknown)}")
    if present := excluded & imports:
        raise ValueError(f"release-only imports present in comparison: {sorted(present)}")
    for root in excluded:
        del config["import"][root]
        config["callback"].pop(root, None)
        config["physical"].pop(root, None)
    config["owned"] = {
        pair: owner for pair, owner in config["owned"].items() if pair[0] not in excluded
    }
    for slot, target in config["release-rustslot"]:
        if config["rustslot"].get(slot) != [target]:
            raise ValueError(f"unknown release-only Rust slot: {slot} {target}")
        if target in exports:
            raise ValueError(f"release-only Rust slot present in comparison: {slot} {target}")
        del config["rustslot"][slot]
    return excluded


def comparison_lock(release, extra, excluded):
    return {pair for pair in release if pair[0] not in excluded} | extra


def comparison_dynamic_lock(release, actual, excluded):
    if unknown := excluded - release:
        raise ValueError(f"unknown release-only slots: {sorted(unknown)}")
    if present := excluded & actual:
        raise ValueError(f"release-only slots present in comparison: {sorted(present)}")
    return release - excluded


def rust_symbols(text, native_runtime=frozenset()):
    defined, undefined = set(), set()
    builtins = False
    for line in text.splitlines():
        if line.endswith("]:"):
            builtins = "[compiler_builtins-" in line
        fields = line.split()
        if len(fields) > 1 and len(fields[1]) == 1:
            name, kind = fields[:2]
            # build_rust.py orders libgcc/libm/ROM before Rust's weak fallbacks.
            if builtins and kind in "WV" and name in native_runtime:
                continue
            (undefined if kind in "Uwv" else defined).add(name)
    return defined, undefined - defined


def objects(lines, build_dir=None):
    """GNU readelf -SW -sW -rW; retain allocated sections, not debug references."""
    graph, definitions, symbols, tables, functions = {}, defaultdict(set), {}, {}, set()
    local_data = set()
    obj, sections, relocs, syms, section = "", {}, defaultdict(list), {}, None

    lto = fat = False

    def finish():
        if lto and not fat:
            raise ValueError(f"{obj}: native LTO requires -ffat-lto-objects")
        for index, (name, size) in sections.items():
            node = (obj, name)
            graph[node], tables[node] = set(), []
            for offset, symbol, kind in relocs[index]:
                if symbol not in syms:
                    raise ValueError(
                        f"{obj}:{name}: missing relocation symbol {symbol}"
                    )
                target, target_index, _, _, binding, _ = syms[symbol]
                destination = (
                    (obj, sections[target_index][0])
                    if binding == "LOCAL" and target_index in sections
                    else target
                )
                graph[node].add(destination)
                tables[node].append((offset, destination, kind))
        for name, index, value, size, binding, kind in syms.values():
            if index in sections:
                node = (obj, sections[index][0])
                symbols[(obj, name)] = (node, value, size)
                if binding == "LOCAL" and size and not node[1].startswith(".text"):
                    local_data.add((obj, name))
                if binding in {"GLOBAL", "WEAK", "UNIQUE"}:
                    definitions[name].add(node)
                    if kind == "FUNC":
                        functions.add(name)

    for line in lines:
        if line[:1].isdigit() and section is None:
            continue
        if line.startswith("File: "):
            finish()
            lto = fat = False
            obj, sections, relocs, syms, section = (
                line[6:].strip(),
                {},
                defaultdict(list),
                {},
                None,
            )
            if build_dir is not None:
                obj = str(Path(obj).relative_to(build_dir))
        elif match := re.match(
            r"\s*\[\s*(\d+)\]\s+(\S+)\s+\S+\s+\S+\s+(\S+)\s+(\S+)\s+\S+\s+(\S+)", line
        ):
            index, name, offset, size, flags = match.groups()
            if name.startswith(".gnu.lto_"):
                lto = True
                # Fat objects carry the same native sections and relocations used
                # below. Slim objects also have an empty .text, so check GCC's flag.
                if name == ".gnu.lto_.opts":
                    with ((build_dir or Path()) / obj).open("rb") as stream:
                        stream.seek(int(offset, 16))
                        fat = b"'-ffat-lto-objects'" in stream.read(int(size, 16))
            if "A" in flags:
                sections[int(index)] = (name, int(size, 16))
        elif line.startswith("Relocation section "):
            name = line.split("'")[1].removeprefix(".rela")
            section = next((i for i, (n, _) in sections.items() if n == name), None)
        elif match := re.match(
            r"\s*(\d+):\s+([0-9a-f]+)\s+(0x[0-9a-f]+|\d+)\s+(\S+)\s+(\S+)\s+\S+\s+(\S+)\s+(\S+)",
            line,
        ):
            number, value, size, kind, binding, index, name = match.groups()
            syms[int(number)] = (
                name,
                int(index) if index.isdigit() else index,
                int(value, 16),
                int(size, 16) if size.startswith("0x") else int(size),
                binding,
                kind,
            )
        elif section is not None and (
            match := re.match(r"([0-9a-f]+)\s+([0-9a-f]+)\s+(\S+)", line)
        ):
            offset, info, kind = match.groups()
            symbol = int(info, 16) >> 8
            if symbol:  # R_RISCV_RELAX / ALIGN have no target.
                relocs[section].append((int(offset, 16), symbol, kind))
    finish()
    return graph, definitions, symbols, tables, functions, local_data


@lru_cache(maxsize=64)
def callback_types(text):
    names = set(re.findall(r"typedef[^;{}]*\(\s*\*(\w+)\s*\)[^;{}]*;", text))
    structures = [
        (body, alias or tag)
        for tag, body, alias in re.findall(
            r"(?:typedef\s+)?struct(?:\s+(\w+))?\s*\{([^{}]*)\}\s*(\w+)?\s*;", text
        )
        if alias or tag
    ]
    while True:
        previous = len(names)
        for body, name in structures:
            if re.search(r"\(\s*\*", body) or names.intersection(
                re.findall(r"\w+", body)
            ):
                names.add(name)
        if len(names) == previous:
            return names


def takes_callback(declaration, types):
    return bool(
        re.search(r"\(\s*\*", declaration)
        or types.intersection(re.findall(r"\w+", declaration))
    )


@lru_cache(maxsize=128)
def fields(text, struct):
    match = re.search(
        r"typedef\s+struct(?:\s+\w+)?\s*\{([^{}]*)\}\s*" + struct + r"\s*;", text
    )
    if not match:
        raise ValueError(f"cannot find preprocessed {struct}")
    aliases = {
        m[1]: m[0].removeprefix("typedef")
        for m in re.finditer(r"typedef[^;{}]*\(\s*\*(\w+)\s*\)[^;{}]*;", text)
    }
    callbacks = callback_types(text) - {struct}
    result = []
    for declaration in match[1].split(";"):
        if not declaration.strip():
            continue
        alias = re.fullmatch(r"\s*(\w+)\s+(\w+)\s*", declaration)
        if alias and alias[1] in aliases:
            declaration = aliases[alias[1]].replace(alias[1], alias[2], 1)
        pointers = re.findall(r"\(\s*\*(\w*)\s*\)", declaration)
        if pointers:
            name = pointers[0]
        else:
            data = re.fullmatch(
                r"\s*(?:const\s+)?\w+\s*(?:\*\s*(?:const\s*)?)+(\w+)\s*", declaration
            )
            if not data:
                raise ValueError(f"{struct}: non-pointer field: {declaration.strip()}")
            name = data[1]
        parameters = re.split(r"\(\s*\*\w+\s*\)", declaration, maxsplit=1)
        callback = len(parameters) == 2 and takes_callback(parameters[1], callbacks)
        result.append((name, callback))
    return result


def select_functions(pattern, symbols, definitions, roots):
    if pattern.startswith("root:"):
        selected = [
            target
            for root, targets in roots.items()
            if re.fullmatch(pattern[5:], root)
            for target in targets
        ]
        nodes = set()
        for target in selected:
            nodes.update(
                {target} if isinstance(target, tuple) else definitions.get(target, ())
            )
    else:
        nodes = {
            node
            for (_, name), (node, _, size) in symbols.items()
            if size and node[1].startswith(".text") and re.fullmatch(pattern, name)
        }
    if not nodes:
        raise ValueError(f"manual edge: no native function matches {pattern}")
    return nodes


def dynamic_edges(native, exports, config, headers, roots):
    graph, definitions, symbols, tables, _, _ = native
    function_symbols = {
        key: value
        for key, value in symbols.items()
        if value[2] and value[0][1].startswith(".text")
    }
    data_symbols = [
        (key[1], value)
        for key, value in symbols.items()
        if value[2] and not value[0][1].startswith(".text")
    ]
    for name, values in config["dispatch"].items():
        if len(values) not in (2, 3):
            raise ValueError(f"dispatch {name}: expected caller target [vtable-method]")
        caller, target, *method = values
        callers = select_functions(caller, function_symbols, definitions, roots)
        if method:
            matches = [
                (symbol, value)
                for symbol, value in data_symbols
                if re.fullmatch(target, symbol)
            ]
            if not matches:
                raise ValueError(f"dispatch {name}: missing vtable {target}")
            targets = set()
            for symbol, (node, start, size) in matches:
                slots = {
                    dest
                    for offset, dest, _ in tables[node]
                    if start <= offset < start + size
                    and re.fullmatch(
                        method[0],
                        dest[1].removeprefix(".text.")
                        if isinstance(dest, tuple)
                        else dest,
                    )
                }
                if not slots:
                    raise ValueError(
                        f"dispatch {name}: no named method {method[0]} in {symbol}"
                    )
                targets.update(slots)
        else:
            targets = select_functions(target, function_symbols, definitions, roots)
        for node in callers:
            graph[node].update(targets)
    for slot, values in config["rustfill"].items():
        if len(values) != 2 or "." not in slot:
            raise ValueError(f"rustfill {slot}: expected Struct.field caller header")
        caller, header = values
        struct, field = slot.split(".", 1)
        if field not in dict(fields(headers[header], struct)):
            raise ValueError(f"rustfill {slot}: missing header field")
        exports.add(slot)
        for node in select_functions(caller, function_symbols, definitions, roots):
            graph[node].add(slot)
    for slot, (_, header) in config["rustfill"].items():
        struct = slot.split(".", 1)[0]
        missing = {
            f"{struct}.{field}" for field, _ in fields(headers[header], struct)
        } - config["rustfill"].keys()
        if missing:
            raise ValueError(
                f"Rust-filled table needs caller contracts for every slot: {sorted(missing)}"
            )


def dynamic_inventory(native, exports, config=None, headers=None):
    """Ratchet named function slots, including tables outside the port closure."""
    graph, definitions, symbols, tables, functions, local_data = native
    named_fields = {}
    if config:
        for label, (pattern, struct, header) in config["table"].items():
            matches = [key for key in symbols if re.fullmatch(pattern, key[1])]
            if len(matches) != 1:
                raise ValueError(f"{label}: expected one table, found {len(matches)}")
            key = matches[0]
            names = [name for name, _ in fields(headers[header], struct)]
            if symbols[key][2] != 4 * len(names):
                raise ValueError(f"{label}: table size/header field mismatch")
            if key in named_fields:
                raise ValueError(f"{label}: multiple field contracts for one table")
            named_fields[key] = names
    reverse = defaultdict(set)
    for source, targets in [*graph.items(), *definitions.items()]:
        for target in targets:
            reverse[target].add(source)
    hot, queue = set(exports), deque(exports)
    while queue:
        for source in reverse[queue.popleft()] - hot:
            hot.add(source)
            queue.append(source)
    slots, all_vtables, local_owners = set(), set(), {}
    for (obj, name), (node, start, size) in symbols.items():
        identity = name
        if (obj, name) in local_data:
            # Library hash directories and absolute build roots are incidental.
            source = re.sub(r"^lib[0-9a-f]+/", "", obj)
            identity += "@" + source
            if identity in local_owners and local_owners[identity] != obj:
                raise ValueError(f"ambiguous local table identity: {identity}")
            local_owners[identity] = obj
        if name.startswith("_ZTV"):
            all_vtables.add(identity)
        if not size or node[1].startswith(".text"):
            continue
        for offset, target, kind in tables[node]:
            if not start <= offset < start + size or target not in hot:
                continue
            function = (
                target[1].startswith(".text")
                if isinstance(target, tuple)
                else target in functions or target in exports
            )
            if function:
                if kind != "R_RISCV_32" or (offset - start) % 4:
                    raise ValueError(
                        f"{name}: unsupported function-table relocation {kind}"
                    )
                index = (offset - start) // 4
                field = (
                    named_fields[(obj, name)][index]
                    if (obj, name) in named_fields
                    else str(index)
                )
                slots.add((identity, field))
    if config:
        # These slots are populated in Rust inside individual, stack-bound
        # source descriptors. There is no native data relocation to decode.
        for slot, targets in config["rustslot"].items():
            if "." not in slot or len(targets) != 1 or targets[0] not in exports:
                raise ValueError(f"rustslot {slot}: expected one exact Rust export, got {targets}")
            slots.add((slot, targets[0]))
        for slot, (_, header) in config["rustfill"].items():
            struct, field = slot.split(".", 1)
            if field not in dict(fields(headers[header], struct)):
                raise ValueError(f"rustfill {slot}: missing header field")
            slots.add((struct, field))
    return slots, {
        "vtables": len(all_vtables),
        "hot_vtables": len({n for n, _ in slots if n.startswith("_ZTV")}),
        "hot_tables": len({n for n, _ in slots if not n.startswith("_ZTV")}),
    }


def compare_dynamic(actual, baseline):
    return [
        f"new dynamic slot {' '.join(slot)}: review its callers and update dispatch/rustfill contracts"
        for slot in sorted(actual - baseline)
    ] + [
        f"stale dynamic slot {' '.join(slot)}: review removal and regenerate"
        for slot in sorted(baseline - actual)
    ]


def analyse(native, rust, config, headers):
    graph, definitions, symbols, tables, functions, _ = native
    exports, imports = rust
    exports = set(exports)
    roots = {name: {name} for name in imports & definitions.keys()}
    errors, groups = (
        [],
        {
            "direct": set(roots),
            "direct_functions": set(roots) & functions,
            "direct_data": set(roots) - functions,
        },
    )
    for root in sorted(roots.keys() - config["import"].keys()):
        errors.append(
            f"{root}: new direct import requires a reviewed import contract, including callback parameters"
        )
    for root in sorted(config["import"].keys() - roots.keys()):
        errors.append(f"{root}: stale direct import contract")
    declarations = "\n".join(dict.fromkeys(headers.values()))
    types = callback_types(declarations)
    for root in groups["direct_functions"]:
        signatures = re.findall(
            r"\b" + re.escape(root) + r"\s*\(([^;{}]*)\)\s*;", declarations
        )
        if (
            any(takes_callback(signature, types) for signature in signatures)
            and root not in config["callback"]
        ):
            errors.append(
                f"{root}: direct import with callback parameters missing policy/reason"
            )
    pending_patches = set(config["patch"])
    reserved = set(config["reserved"])
    for label, (pattern, struct, header) in config["table"].items():
        matches = [
            (obj, name, value)
            for (obj, name), value in symbols.items()
            if re.fullmatch(pattern, name)
        ]
        if len(matches) != 1:
            raise ValueError(f"{label}: expected one table, found {len(matches)}")
        _obj, _name, (node, start, size) = matches[0]
        slots = fields(headers[header], struct)
        records = [r for r in tables[node] if start <= r[0] < start + size]
        patched = {}
        for index, (field, _) in enumerate(slots):
            root = f"{label}.{field}"
            if root in reserved:
                if config["reserved"][root] or root in config["patch"]:
                    raise ValueError(f"reserved slot {root} cannot have a target")
                # No relocation is allowed here. The linked leaf audit verifies zero.
                patched[start + 4 * index] = set()
                reserved.remove(root)
            if root in config["patch"]:
                values = config["patch"][root]
                if len(values) != 1:
                    raise ValueError(f"patch {root}: expected one native function")
                targets = select_functions(values[0], symbols, definitions, roots)
                if len(targets) != 1:
                    raise ValueError(f"patch {root}: expected one native function")
                patched[start + 4 * index] = targets
                pending_patches.remove(root)
        if (
            size != 4 * len(slots)
            or sorted(
                [r[0] - start for r in records] + [offset - start for offset in patched]
            )
            != list(range(0, size, 4))
            or any(r[2] != "R_RISCV_32" for r in records)
        ):
            raise ValueError(
                f"{label}: table size/slot/relocation mismatch: {size} bytes, {len(slots)} slots, {len(records)} relocations"
            )
        groups[label] = set()
        starts = {offset: {target} for offset, target, _ in records} | patched
        for index, (field, callback) in enumerate(slots):
            root = f"{label}.{field}"
            if root in config["reserved"]:
                continue
            roots[root] = starts[start + 4 * index]
            groups[label].add(root)
            if callback and root not in config["callback"]:
                errors.append(f"{root}: callback-taking slot missing policy/reason")
    if pending_patches:
        raise ValueError(f"stale patched slots: {sorted(pending_patches)}")
    if reserved:
        raise ValueError(f"stale reserved slots: {sorted(reserved)}")
    errors += [
        f"{root}: stale callback contract"
        for root in sorted(config["callback"].keys() - roots.keys())
    ]
    dynamic_edges(native, exports, config, headers, roots)
    paths = {}
    for root, starts in sorted(roots.items()):
        queue = deque((node, []) for node in sorted(starts, key=str))
        seen = set()
        while queue:
            node, path = queue.popleft()
            if node in seen:
                continue
            seen.add(node)
            label = node[1] if isinstance(node, tuple) else node
            path = path + [label]
            if isinstance(node, str):
                if node in exports:
                    paths[(root, node)] = path
                targets = definitions.get(node, ())
            else:
                targets = graph[node]
            queue.extend((target, path) for target in sorted(targets, key=str))
    return paths, groups, errors


def compare(paths, lock, config, release_lock=None):
    errors = []
    for pair in sorted(paths.keys() - lock):
        errors.append(
            f"new {pair[0]} -> {pair[1]}\n  path: "
            + " -> ".join(paths[pair])
            + "\n  fix: call the Rust owner directly; review any deliberate policy/lock addition"
        )
    for root, symbol in sorted(lock - paths.keys()):
        errors.append(
            f"stale {root} -> {symbol}: regenerate the lock after reviewing the removed path"
        )
    owners = Counter()
    classes = Counter()
    used_owners = set()
    for pair in paths:
        root, symbol = pair
        if pair in config["owned"]:
            if symbol in config["physical"].get(root, []):
                errors.append(f"{root} -> {symbol}: duplicate exact ownership")
            classes["owned"] += 1
            owners[config["owned"][pair][0]] += 1
            continue
        if symbol in config["physical"].get(root, []):
            classes["physical"] += 1
            continue
        if release_lock is not None and pair not in release_lock:
            errors.append(
                f"{root} -> {symbol}: comparison-only re-entry needs an exact owner"
            )
            classes["unowned"] += 1
            continue
        matches = [
            (kind, entries[root][0])
            for kind, entries in config.items()
            if kind in OWNERS and root in entries
        ]
        if len(matches) != 1:
            errors.append(
                f"{root}: Rust re-entry has no unique inherited/deferred owner"
            )
            classes["unowned"] += 1
        else:
            kind, owner = matches[0]
            used_owners.add(root)
            owners[owner] += 1
            classes[kind] += 1
    for root, symbol in sorted(config["owned"].keys() - paths.keys()):
        errors.append(f"{root} -> {symbol}: stale exact owner")
    for kind in OWNERS:
        errors += [
            f"{root}: stale {kind} owner"
            for root in sorted(config[kind].keys() - used_owners)
        ]
    for root, symbols in config["physical"].items():
        errors += [
            f"{root} -> {symbol}: stale physical contract"
            for symbol in symbols
            if (root, symbol) not in paths
        ]
    summary = (
        f"classes={dict(sorted(classes.items()))} owners={dict(sorted(owners.items()))}; common path clean: "
        + ("no" if classes["inherited"] or classes["unowned"] else "yes")
    )
    return errors, summary


def object_files(build, project, text, prefix):
    """Follow ld inputs. A reused build tree can contain retired objects."""
    live = text.partition("Linker script and memory map")[2].partition("Cross Reference Table")[0]
    root = build.resolve()
    files, archives = set(), set()
    for name in re.findall(r"^LOAD (.+)$", live, re.M):
        path = (project / name).resolve()
        if not path.is_relative_to(root):
            continue  # SDK libraries and temporary LTO partitions
        relative = path.relative_to(root)
        if relative.parts[0] == "rust":
            if path.name == "libxp_ffi.a":
                archives.add(build / relative)
        elif path.suffix == ".o":
            files.add(build / relative)
        elif path.name == "libFrameworkArduino.a":
            # The core includes a patched HWCDC. Verify that each loose
            # object really is the member selected from this archive.
            members = set(re.findall(re.escape(name) + r"\(([^()/]+\.o)\)", text))
            for member in sorted(members):
                candidates = [p for folder in ("FrameworkArduino", "patched")
                              for p in (build / folder).rglob(member) if p.name == member]
                data = subprocess.check_output([prefix + "ar", "p", path, member])
                matches = [p for p in candidates if p.read_bytes() == data]
                if len(matches) != 1:
                    raise ValueError(f"missing or ambiguous linked member {name}({member})")
                files.add(matches[0])
    if not files or len(archives) != 1:
        raise ValueError(f"expected native objects and one linked Rust archive in map for {build}")
    return sorted(files), sorted(archives)


def preprocess(args, config):
    required_headers = {header for _, _, header in config["table"].values()}
    required_headers.update(value[1] for value in config["rustfill"].values())
    required_headers.update(
        str(path.relative_to(args.source))
        for crate in ("xp-ffi", "crust-firmware", "crust-platform", "crust-sys")
        for path in (args.source / "rust/crates" / crate / "include").glob("*.h")
    )
    combined = subprocess.check_output(
        [
            args.tool_prefix + "g++",
            "-E",
            "-P",
            "-x",
            "c++",
            "-DXP_SD_FONT_CATALOG",
            "-DARDUINO=1",  # Match the firmware ABI, excluding host diagnostic observers.
            "-DFREEINK_BAND_ONLY=1",  # Every C3 image. See platformio.ini.
            *[
                part
                for header in sorted(required_headers)
                for part in ("-include", str(args.source / header))
            ],
            "-",
        ],
        input="",
        text=True,
    )
    return required_headers, combined


def hook_key(args, files, archive, runtime, headers, combined):
    """Hash both the bytes read by the checker and the sources behind the objects."""
    key = hashlib.sha256()
    key.update(json.dumps([str(args.build_dir.resolve()), str(args.source.resolve()),
                           args.report, args.fbf_compare, args.ssd1677_resident, args.log_level]).encode())
    key.update(hashlib.sha256(combined.encode()).digest())

    def add(path):
        # Names matter for file-local symbols. Frame every record unambiguously.
        key.update(os.fsencode(path.absolute()) + b"\0")
        with path.open("rb") as stream:
            digest = hashlib.sha256()
            while block := stream.read(1024 * 1024):
                digest.update(block)
            key.update(digest.digest())

    for tool in ("gcc", "g++", "nm", "readelf", "objdump", "ar"):
        name = args.tool_prefix + tool
        program = shutil.which(name)
        if not program:
            raise FileNotFoundError(name)
        add(Path(program))
    for path in (Path(__file__), HERE / "check_rust_ports_build.py", HERE / "link_map.py",
                 args.build_dir / "firmware.map", args.build_dir / "firmware.elf", args.policy,
                 args.lock, args.dynamic_lock, *map(Path, runtime), archive, *files):
        add(path)
    for name in sorted(headers):
        add(args.source / name)

    def fail(error):
        raise error

    roots = ("src", "lib", "rust/crates", "rust/vendor", "freeink-sdk/libs", ".pio/libdeps/default")
    for directory in [args.source / root for root in roots] + [args.build_dir / "patched"]:
        if not directory.exists():
            continue
        for base, dirs, names in os.walk(directory, onerror=fail):
            dirs.sort()
            for name in sorted(names):
                if name.endswith((".rs", ".c", ".cpp", ".cc", ".cxx", ".h", ".hpp", ".inc", ".S")):
                    add(Path(base) / name)
    return key


def hook_report(path, key, report=None):
    """Only the hook publishes. A partial or corrupt file is a cache miss."""
    if report is None:
        try:
            checksum, body = path.read_bytes().split(b"\n", 1)
        except (OSError, ValueError):
            return None
        key.update(body)
        if checksum == key.hexdigest().encode():
            return body.decode()
    else:
        body = report.encode()
        key.update(body)
        temporary = path.with_suffix(f".{os.getpid()}.tmp")
        temporary.write_bytes(key.hexdigest().encode() + b"\n" + body)
        temporary.replace(path)


def shadow_hash(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def shadow_transfers(lines, functions):
    """Use linked destinations, including tails. Keep every undecided site."""
    starts = sorted(functions)

    def containing(address):
        i = bisect_right(starts, address) - 1
        if i >= 0 and address < starts[i] + functions[starts[i]]["size"]:
            return starts[i]

    direct = defaultdict(list)
    unresolved = []
    # Track possible ABI return values only along straight-line copies.
    # This is a diagnostic hint, never a resolved target. Do not infer that
    # the nearest previous call produced the pointer in a saved register.
    values = {}
    active = None
    for line in lines:
        fields = line.rstrip().split("\t")
        if len(fields) < 3 or not fields[0].endswith(":"):
            values.clear()
            continue
        pc, op = int(fields[0][:-1], 16), fields[2].strip()
        operands = fields[3] if len(fields) > 3 else ""
        caller = containing(pc)
        if active != caller:
            values.clear()
            active = caller
        if op == "mv":
            dst, src = operands.split(",")
            if src in values:
                values[dst] = values[src]
            else:
                values.pop(dst, None)
            continue
        if op in ("ret", "mret", "ecall") or (op == "jr" and operands.strip() == "ra"):
            values.clear()
            continue
        if op in ("jr", "jalr"):
            dest = re.search(r"#\s*([0-9a-f]+)\b", operands)
        elif op in ("jal", "j") or re.fullmatch(r"b(?:eq|ne|lt|ge|gt|le)u?z?", op):
            dest = re.match(r"(?:[^\s,]+,)*([0-9a-f]+)\b", operands)
        else:
            values.pop(operands.partition(",")[0], None)
            continue
        target = containing(int(dest[1], 16)) if dest else None
        if caller is None or target is None:
            path = [functions[caller]["name"] if caller is not None else hex(pc)]
            register = operands.strip()
            if register in values:
                at, callee = values[register]
                path.append(f"possible result of {functions[callee]['name']} at {at:#x} via {register}")
            path.append(f"{pc:#x} {op} {operands.strip()}")
            unresolved.append(dict(kind="unknown destination" if dest else "indirect",
                                   caller=hex(caller) if caller is not None else None, pc=hex(pc), path=path))
        elif target != caller:
            direct[caller].append((pc, target))
        if op in ("jal", "jalr"):
            values = {reg: value for reg, value in values.items() if reg.startswith("s")}
            if target is not None and caller != target:
                values["a0"] = pc, target
        else:
            values.clear()
    return direct, unresolved


def shadow_types(prefix, elf, functions):
    """Bind a concrete subprogram DIE, including specification/origin references.

    An offset alone is meaningless across builds. Pair it with the ELF hash
    in the report so the complete parameter and result type graph is pinned.
    """
    with subprocess.Popen([prefix + "readelf", "--debug-dump=info", elf],
                          stdout=subprocess.PIPE, text=True, errors="replace") as process:
        die = None
        for line in process.stdout:
            if ">: Abbrev Number:" in line and "><" in line:
                die = line.split("><")[1].split(">")[0] if "(DW_TAG_subprogram)" in line else None
            elif die and "DW_AT_low_pc" in line:
                address = re.search(r"0x[0-9a-f]+", line)
                if address and int(address[0], 16) in functions:
                    functions[int(address[0], 16)]["types"].append(die)
                die = None
        if process.wait():
            raise ValueError("cannot read shadow subprogram types")


def shadow_rust_functions(text, sizes):
    # An input can hold many functions (especially the cold Rust sections).
    # Classify by the containing range, never a spelling or just its start.
    ranges = {}
    for address, size in re.findall(
        r"^ +(?:\.\S+ +)?(0x\w+) +(0x\w+) +[^\n]*libxp_ffi\.a\(", text, re.M
    ):
        if int(size, 16):
            ranges[int(address, 16)] = int(address, 16) + int(size, 16)
    starts = sorted(ranges)
    rust = set()
    for addr, size in sizes.items():
        index = bisect_right(starts, addr) - 1
        if index >= 0 and addr + size <= ranges[starts[index]]:
            rust.add(addr)
    return rust


def shadow_image(elf, prefix):
    from link_map import checked_map

    text = checked_map(elf, prefix=prefix).partition("Linker script and memory map")[2]

    def output(tool, *options):
        return subprocess.check_output([prefix + tool, *options, elf], text=True, errors="replace")

    sections = []
    for size, start, offset in re.findall(
        r"^\s*\d+ \.\S+\s+(\w+)\s+(\w+)\s+\w+\s+(\w+)\s+", output("objdump", "-h"), re.M
    ):
        sections.append((int(start, 16), int(size, 16), int(offset, 16)))
    blob = elf.read_bytes()

    def read(address, size):
        for start, length, offset in sections:
            if start <= address and address + size <= start + length:
                begin = offset + address - start
                return blob[begin:begin + size]
        raise ValueError(f"no image bytes at {address:#x}")

    names, sizes, data = defaultdict(set), {}, defaultdict(list)
    for row in output("nm", "-nS", "--defined-only").splitlines():
        match = re.match(r"^([0-9a-f]+) (?:([0-9a-f]+) )?([a-zA-Z]) (\S+)$", row)
        if not match:
            continue
        addr, size, kind, name = match.groups()
        addr, size = int(addr, 16), int(size or "0", 16)
        if kind in "tTwW":
            names[addr].add(name)
            if size:
                sizes[addr] = max(size, sizes.get(addr, 0))
        elif kind in "rRdDvV" and size:
            data[name].append((addr, size))
    rust = shadow_rust_functions(text, sizes)
    functions = {
        addr: dict(name="|".join(sorted(names[addr])), rust=addr in rust, size=size,
                   text=hashlib.sha256(read(addr, size)).hexdigest(), types=[])
        for addr, size in sizes.items()
    }
    if not any(f["rust"] for f in functions.values()):
        raise ValueError("no linked Rust functions")
    shadow_types(prefix, elf, functions)
    with subprocess.Popen([prefix + "objdump", "-d", elf], stdout=subprocess.PIPE,
                          text=True, errors="replace") as process:
        direct, unresolved = shadow_transfers(process.stdout, functions)
        if process.wait():
            raise ValueError("shadow disassembly failed")
    return functions, data, read, direct, unresolved, hashlib.sha256(blob).hexdigest()


def shadow_tables(config, headers, dynamic, data, read, functions, unresolved):
    """Retain the whole ordered dispatch vector, even its cold middle fields."""
    tables = {}
    described = {}

    def table(label, pattern, slots):
        matches = [(name, addr, size) for name, rows in data.items()
                   if re.fullmatch(pattern, name) for addr, size in rows]
        if len(matches) != 1 or matches[0][2] != 4 * len(slots):
            unresolved.append(dict(kind="table extent or identity", path=[label, pattern]))
            return
        symbol, addr, size = matches[0]
        described[symbol] = set(slots)
        raw = read(addr, size)
        rows = []
        for index, field in enumerate(slots):
            root = f"{label}.{field}"
            target = int.from_bytes(raw[index * 4:index * 4 + 4], "little")
            if target not in functions and root not in config["reserved"]:
                unresolved.append(dict(kind="runtime or missing slot", path=[root, hex(target)]))
            rows.append((field, target))
        tables[label] = dict(symbol=symbol, rows=rows)

    for label, (pattern, struct, header) in config["table"].items():
        table(label, pattern, [field for field, _ in fields(headers[header], struct)])
    for name, field in sorted(dynamic):
        symbol = name.partition("@")[0]
        if symbol not in described and field.isdigit() and len(data.get(symbol, ())) == 1:
            size = data[symbol][0][1]
            table(name, re.escape(symbol), [str(i) for i in range(size // 4)])
        if field in described.get(symbol, ()):
            continue
        if name in config["rustslot"] or f"{name}.{field}" in config["rustfill"]:
            unresolved.append(dict(kind="runtime assignment", path=[name, field]))
        else:
            unresolved.append(dict(kind="unbound dynamic slot", path=[name, field]))
    return tables


def shadow_routes(functions, edges, tables, unresolved, lock, context):
    """One witness per entry site and first Rust destination, without cycles."""
    routes = []
    bindings = {}
    context_id = shadow_hash(context)
    for addr, fn in sorted(functions.items()):
        bindings[addr] = shadow_hash([context_id, fn])
        if "|" in fn["name"]:
            unresolved.append(dict(kind="alias identity", path=[fn["name"], hex(addr)]))
    used = set()

    @lru_cache(maxsize=None)
    def returns(entry):
        seen = {entry}
        queue = deque([(entry, (entry,))])
        found = []
        while queue:
            current, path = queue.popleft()
            if functions[current]["rust"]:
                found.append(path)
                continue
            for _, target in edges.get(current, ()):
                if target not in seen:
                    seen.add(target)
                    queue.append((target, (*path, target)))
        return found

    def add(kind, root, dispatch, path):
        used.update(path)
        names = [functions[a]["name"] for a in path]
        if kind == "slot":
            names.insert(0, root)
        # The legacy pair may cover a suffix. It never pins the Rust call
        # site, function body, feature, types and ordered vector together.
        suffix = (root, names[-1]) in lock
        identity = shadow_hash([context_id, kind, root, dispatch, [bindings[a] for a in path]])
        routes.append(dict(kind=kind, root=root, dispatch=dispatch, path=names,
                           addresses=[hex(a) for a in path], pair_held=suffix, identity=identity))

    for caller in sorted(edges):
        if not functions[caller]["rust"]:
            continue
        for pc, target in edges[caller]:
            if functions[target]["rust"]:
                continue
            root = functions[target]["name"]
            witnesses = returns(target)
            if not witnesses:
                add("import", root, hex(pc), (caller, target))
            for path in witnesses:
                add("reentry", root, hex(pc), (caller, *path))
    for label, table in sorted(tables.items()):
        vector = [(field, bindings.get(addr, hex(addr))) for field, addr in table["rows"]]
        digest = shadow_hash([table["symbol"], vector])
        for index, (field, addr) in enumerate(table["rows"]):
            if addr not in functions:
                continue
            dispatch = [index, digest]
            for path in returns(addr) or [(addr,)]:
                add("slot", f"{label}.{field}", dispatch, path)
    for row in unresolved:
        if row.get("caller"):
            addr = int(row["caller"], 16)
            used.add(addr)
            row["identity"] = shadow_hash([bindings[addr], row["path"], row["pc"]])
    for addr in sorted(used):
        if not functions[addr]["types"]:
            unresolved.append(dict(kind="missing subprogram types", path=[functions[addr]["name"], hex(addr)]))
    for root, target in sorted(lock - {(r["root"], r["path"][-1]) for r in routes}):
        unresolved.append(dict(kind="lock path not reconstructed", path=[root, target]))
    return dict(context=context, routes=routes, tables=tables,
                functions={hex(a): functions[a] for a in sorted(used)},
                unresolved=unresolved, counts=dict(Counter(r["kind"] for r in routes)),
                unresolved_counts=dict(Counter(r["kind"] for r in unresolved)))


def shadow_findings(shadow, baseline):
    """A shadow comparison is diagnostic. Never feed this into compare()."""
    known = {r["identity"] for r in baseline.get("routes", ())}
    pending = {shadow_hash(r) for r in baseline.get("unresolved", ())}
    errors = ["unheld " + r["kind"] + ": " + " -> ".join(r["path"])
              for r in shadow["routes"] if r["identity"] not in known]
    errors += ["unresolved " + r["kind"] + ": " + " -> ".join(r["path"])
               for r in shadow["unresolved"] if shadow_hash(r) not in pending]
    return errors


def write_shadow(args, config, headers, dynamic, lock):
    """Optional side report. Neither the gate result nor its cache depends on it."""
    try:
        elf = args.shadow_image or args.build_dir / "firmware.elf"
        functions, data, read, direct, unresolved, digest = shadow_image(elf, args.tool_prefix)
        tables = shadow_tables(config, headers, dynamic, data, read, functions, unresolved)
        contracts = {k: config[k] for k in ("table", "patch", "dispatch", "rustfill", "rustslot")}
        context = dict(elf_sha256=digest, profile=elf.parent.name, cfg=sorted(args.shadow_cfg),
                       ssd1677_resident=args.ssd1677_resident, comparison=args.fbf_compare,
                       headers=shadow_hash(headers), dispatch=shadow_hash(contracts))
        if not args.shadow_cfg:
            unresolved.append(dict(kind="missing cfg", path=[str(elf)]))
        shadow = shadow_routes(functions, direct, tables, unresolved, lock, context)
        before = json.loads(args.shadow_baseline.read_text())["shadow"] if args.shadow_baseline else {}
        shadow["findings"] = shadow_findings(shadow, before)
        with args.shadow.open("x") as stream:
            json.dump({"shadow": shadow}, stream, indent=2)
            stream.write("\n")
        print(f"rust-ports: shadow {context['profile']} {shadow['counts']} "
              f"{len(unresolved)} unresolved, {len(shadow['findings'])} findings [REPORT ONLY]")
    except Exception as error:
        # Incomplete evidence must be visible, including failures of optional
        # tools or a refused overwrite. It must never fail the mandatory gate.
        print(f"rust-ports: shadow unresolved: {error} [REPORT ONLY]")


CONTRACTS = {"routes": "ports.lock", "slots": "dynamic.lock", "policy_imports": "policy.txt",
             "comparison_routes": "fbf-compare.lock", "comparison_slots": "fbf-compare.dynamic.lock",
             "comparison_imports": "fbf-compare.policy"}


def contracts(read):
    """Declared permissions only. The linked gate still verifies actual use."""
    result = {}
    for counter, name in CONTRACTS.items():
        items = set()
        for line in read("scripts/rust_ports/" + name).splitlines():
            words = line.partition("#")[0].split()
            if not words:
                continue
            if name.endswith((".txt", ".policy")):
                if words[0] != "import":
                    continue
                words = words[:2]
            if len(words) != 2 or tuple(words) in items:
                raise ValueError(f"{name}: malformed or duplicate entry {line}")
            items.add(tuple(words))
        result[counter] = items
    return result


def source_contracts(base):
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", base + "^{commit}"], text=True).strip()
    old = contracts(lambda path: subprocess.check_output(["git", "show", f"{commit}:{path}"], text=True))
    new = contracts(lambda path: Path(path).read_text())
    errors = []
    for key, items in new.items():
        print(f"{key}: {len(items)}")
        errors.extend(f"new {key}: {' '.join(item)}" for item in sorted(items - old[key]))
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


def main(*, reuse=False):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--build-dir", type=Path, default=HERE.parent / ".pio/build/default"
    )
    parser.add_argument("--source", type=Path, default=HERE.parent)
    parser.add_argument(
        "--tool-prefix",
        default=(
            shutil.which("riscv32-esp-elf-nm")
            or str(
                Path.home()
                / ".platformio/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-nm"
            )
        ).removesuffix("nm"),
        help="path ending in riscv32-esp-elf-",
    )
    parser.add_argument("--policy", type=Path, default=HERE / "rust_ports/policy.txt")
    parser.add_argument("--lock", type=Path, default=HERE / "rust_ports/ports.lock")
    parser.add_argument(
        "--report", action="store_true", help="print failures but exit zero"
    )
    parser.add_argument(
        "--write-lock",
        type=Path,
        help="write a candidate, never silently update the checked-in lock",
    )
    parser.add_argument(
        "--json", type=Path, help="write paths and inventory for review"
    )
    parser.add_argument(
        "--dynamic-lock", type=Path, default=HERE / "rust_ports/dynamic.lock"
    )
    parser.add_argument("--write-dynamic-lock", type=Path)
    parser.add_argument(
        "--fbf-compare",
        action="store_true",
        help="check the X3 comparison build with its additional policy and port rows",
    )
    parser.add_argument("--ssd1677-resident", action="store_true",
                        help="check imports for the flagged X4 SSD1677 band path")
    parser.add_argument("--build-hook", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--shadow", type=Path, help="write optional linked path diagnostics to a new JSON file")
    parser.add_argument("--shadow-image", type=Path, help="ELF to inspect with its sibling map (shadow only)")
    parser.add_argument("--shadow-cfg", action="append", default=[], help="repeat for the inspected image's cfg flags")
    parser.add_argument("--shadow-baseline", type=Path, help="compare against a previous shadow JSON")
    parser.add_argument("--contracts-only", metavar="BASE",
                        help="compare checked-in port permissions to BASE without a build")
    args = parser.parse_args()
    started = time.monotonic()
    try:
        if args.contracts_only:
            return source_contracts(args.contracts_only)
        cache = args.build_dir / ".rust-ports-report"
        if args.build_hook:
            cache.unlink(missing_ok=True)
        config = policy(args.policy, features=("ssd1677-resident",) if args.ssd1677_resident else ())
        args.log_level = configure_log_imports(config, args.build_dir)
        sys.path.insert(0, str(HERE))
        from c3_jump_layout import check_reach
        from link_map import checked_map
        try:
            text = checked_map(args.build_dir / "firmware.elf", prefix=args.tool_prefix)
            if args.build_dir.name in ("default", "gh_release"):
                check_reach(text)
            files, archives = object_files(args.build_dir, args.source, text, args.tool_prefix)
        except (ValueError, OSError, subprocess.CalledProcessError) as error:
            # Even report mode needs a real inventory for this image.
            print(f"rust-ports: {error}")
            return 1
        for path in files:
            with path.open("rb") as stream:
                prefix = stream.read(20)
            if (
                prefix[:6] != b"\x7fELF\x01\x01"
                or int.from_bytes(prefix[18:20], "little") != 243
            ):
                raise ValueError(
                    f"{path}: expected an ELF32 little-endian RISC-V native object"
                )
        # Match the default C3 multilib used before Rust in build_rust.py.
        runtime = [
            subprocess.check_output(
                [
                    args.tool_prefix + "gcc",
                    "-march=rv32imc_zicsr_zifencei",
                    "-mabi=ilp32",
                    "-fno-rtti",
                    "-print-file-name=" + library,
                ],
                text=True,
            ).strip()
            for library in ("libgcc.a", "libm.a", "libc.a")
        ]
        if not args.fbf_compare:
            required_headers, combined = preprocess(args, config)
        key = None
        if ((reuse or args.build_hook) and args.build_dir.name == "default"
                and not (args.write_lock or args.write_dynamic_lock or args.json
                         or args.report or args.fbf_compare or args.shadow)):
            key = hook_key(args, files, archives[0], runtime, required_headers, combined)
            if not args.build_hook:
                saved = hook_report(cache, key)
                if saved:
                    print("rust-ports: reused build hook report")
                    print(saved)
                    print(f"rust-ports: 0 errors; {time.monotonic() - started:.2f}s")
                    return 0
        print("rust-ports: full check")
        native_names = subprocess.check_output(
            [args.tool_prefix + "nm", "-g", "--defined-only", "-P", *runtime],
            text=True,
        )
        native_runtime = {
            words[0]
            for line in native_names.splitlines()
            if len(words := line.split()) > 1 and words[1] not in "UVWwv"
        }
        rust = rust_symbols(
            subprocess.check_output(
                [args.tool_prefix + "nm", "-g", "-P", str(archives[0])],
                text=True,
            ),
            native_runtime,
        )
        if args.log_level != "2":
            forbidden = set(config["debug-log"]) & rust[1]
            if forbidden:
                raise ValueError(f"debug-log imports compiled with logging below debug: {sorted(forbidden)}")
        if args.fbf_compare:
            excluded = comparison_policy(HERE / "rust_ports/fbf-compare.policy", config, rust[1], rust[0])
        with subprocess.Popen(
            [args.tool_prefix + "readelf", "-SW", "-sW", "-rW", *map(str, files)],
            stdout=subprocess.PIPE,
            text=True,
        ) as process:
            native = objects(process.stdout, args.build_dir)
            if process.wait():
                raise ValueError("readelf failed")
        if args.fbf_compare:
            required_headers, combined = preprocess(args, config)
        headers = dict.fromkeys(required_headers, combined)
        paths, groups, errors = analyse(native, rust, config, headers)
        dynamic, dynamic_counts = dynamic_inventory(
            native, rust[0] | set(config["rustfill"]), config, headers
        )
        dynamic_lock = {
            tuple(line.split())
            for line in args.dynamic_lock.read_text().splitlines()
            if line.strip()
        }
        release_dynamic = dynamic_lock
        if args.fbf_compare:
            extra_dynamic = HERE / "rust_ports/fbf-compare.dynamic.lock"
            extra_slots = {tuple(row.split()) for row in extra_dynamic.read_text().splitlines()}
            if overlap := dynamic_lock & extra_slots:
                errors.append(f"comparison lock duplicates release slots: {sorted(overlap)}")
            dynamic_lock = comparison_dynamic_lock(
                release_dynamic, dynamic, set(config["release-slot"]) | set(config["release-rustslot"])
            ) | extra_slots
        errors += compare_dynamic(dynamic, dynamic_lock)
        lock = {
            tuple(line.split())
            for line in args.lock.read_text().splitlines()
            if line.strip() and not line.startswith("#")
        }
        release_lock = lock if args.fbf_compare else None
        if args.fbf_compare:
            extra = HERE / "rust_ports/fbf-compare.lock"
            extra_pairs = {tuple(row.split()) for row in extra.read_text().splitlines()}
            if overlap := lock & extra_pairs:
                errors.append(f"comparison lock duplicates release pairs: {sorted(overlap)}")
            lock = comparison_lock(lock, extra_pairs, excluded)
        differences, summary = compare(paths, lock, config, release_lock)
        errors += differences
        if args.write_lock:
            rows = paths.keys() - release_lock if args.fbf_compare else paths.keys()
            args.write_lock.write_text(
                "".join(f"{root} {symbol}\n" for root, symbol in sorted(rows))
            )
        if args.write_dynamic_lock:
            slots = dynamic - release_dynamic if args.fbf_compare else dynamic
            args.write_dynamic_lock.write_text(
                "".join(" ".join(slot) + "\n" for slot in sorted(slots))
            )
        inventory = {
            group: {
                "roots": len(roots),
                "reaching_rust": len(roots & {r for r, _ in paths}),
                "pairs": sum(r in roots for r, _ in paths),
            }
            for group, roots in groups.items()
        }
        if args.json:
            args.json.write_text(
                json.dumps(
                    {
                        "inventory": inventory,
                        "paths": {f"{r} {s}": p for (r, s), p in sorted(paths.items())},
                        "errors": errors,
                        "summary": summary,
                        "dynamic": dynamic_counts,
                    },
                    indent=2,
                )
                + "\n"
            )
        report = (f"rust-ports: {inventory}\n"
                  f"rust-ports: {summary}\n"
                  f"rust-ports: dynamic {dynamic_counts} {len(dynamic)} slots")
        if args.build_hook and key is not None and not errors:
            hook_report(cache, key, report)
        print(report)
        for error in errors:
            print("rust-ports:", error)
        print(
            f"rust-ports: {len(errors)} errors; {time.monotonic() - started:.2f}s"
            + (" [REPORT ONLY]" if args.report else "")
        )
        if args.shadow:
            write_shadow(args, config, headers, dynamic | dynamic_lock, lock)
        return int(bool(errors) and not args.report)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        print(f"rust-ports: {error}" + (" [REPORT ONLY]" if args.report else ""))
        return int(not args.report)


if __name__ == "__main__":
    # Importers inspect the full graph via main(), even if a hook report exists.
    raise SystemExit(main(reuse=True))
