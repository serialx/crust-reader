"""Recover source files from both linked bodies and their shared LLVM outlines."""

from collections import defaultdict
import json
import re

from inline_sites import Reader
import linked
from owned_routes import WORK
from owned_types import Types


def matches(path, files):
    name = path.removeprefix("./")
    if name.startswith("crates/"):
        name = "rust/" + name
    return {file for file in files if name == file or name.endswith("/" + file)}


def classify(before, after, files):
    inventories = [x for x in (before, after) if x]
    if not inventories:
        return "review", "missing symbol"
    if any(item.get("issue", "").startswith(("folded", "ambiguous symbol")) for item in inventories):
        return "review", "folded or ambiguous symbol"
    hits = sorted({hit for item in inventories for path in item["files"] for hit in matches(path, files)})
    if hits:
        return "unit", ", ".join(hits)
    for item in inventories:
        if item.get("issue"):
            return "review", item["issue"]
    if len(inventories) != 2:
        return "review", "only one linked body"
    if before["abi"] != after["abi"]:
        return "unit", "argument or result ABI changed"
    left, right = before["layouts"], after["layouts"]
    for key in sorted(left.keys() & right.keys()):
        if left[key] != right[key]:
            if len(left[key]) == len(right[key]) == 1 and key != "DW_TAG_array_type":
                return "unit", "held layout changed: " + key
            return "review", "ambiguous type: " + key
    # An optimizer can expose a built-in scalar temporary on just one side.
    for key in sorted(left.keys() ^ right.keys()):
        if not re.fullmatch(r"bool|char|[iu](?:size|8|16|32|64|128)|f(?:32|64)", key):
            return "review", "unpaired type: " + key
    return "layout", "both PC inventories and held layouts checked"


def frames(out, digest):
    work = out / WORK
    inspection = linked.load_json(work / "inspection.json")
    linked.require(inspection["elf_sha256"] == digest, f"Wrong frame inventory for {out}")
    rows = defaultdict(list)
    with (work / "resolved-calls.jsonl").open() as stream:
        for row in map(json.loads, stream):
            rows[row["name"]].append((row["address"], row["frame"]))
    return rows


def mechanical(op):
    return bool(re.fullmatch(r"(?:lw|sw)\s+(?:ra|s\d+),\d+\((?:sp|a\d)\)|"
                             r"addi\s+(?:sp|a\d),sp,-?\d+|jr\s+t0|ret", op))


def bodies(work, wanted):
    """Use symbol extents so an internal label cannot truncate the PC set."""
    aliases = defaultdict(set)
    ends = {}
    for line in (work / "symbols.txt").read_text().splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) == 4 and fields[2] in "tTwW":
            pc, size, _, name = fields
            aliases[pc].add(name)
            ends[pc] = int(pc, 16) + int(size, 16)
    code = {}
    start = None
    with (work / "all-disassembly.txt").open() as stream:
        for line in stream:
            pc = line[:8]
            if line[8:9] != ":":
                continue
            if pc in wanted or any(n.startswith("OUTLINED_FUNCTION_") for n in aliases.get(pc, ())):
                start = pc
                code[start] = {}
            if start and int(pc, 16) < ends.get(start, 0):
                code[start][pc] = line.split(maxsplit=2)[-1].strip()
            else:
                start = None

    for pc in sorted(wanted):
        group = {}
        todo = [pc]
        issue = ""
        while todo:
            start = todo.pop()
            if start in group:
                continue
            body = code.get(start)
            if not body or len(aliases[start]) != 1:
                issue = "folded or missing symbol at " + start
                continue
            group[start] = body
            for op in body.values():
                todo.extend(re.findall(r"([0-9a-f]{8}) <OUTLINED_FUNCTION_\d+>", op))
            addresses = [int(addr, 16) for addr in body] + [ends[start]]
            if any(y - x not in (2, 4) for x, y in zip(addresses, addresses[1:])):
                issue = "incomplete instruction range at " + start
        yield pc, group, issue


def sources(group, lines):
    files = set()
    issue = ""
    known = {name for pc in group for addr in group[pc] for name, location in lines[addr]
             if re.search(r":[1-9]\d*", location)}
    for start, code in group.items():
        registers = all(map(mechanical, code.values()))
        for pc, op in code.items():
            for name, location in lines[pc]:
                path, _, line = location.rpartition(":")
                if not path or path == "??" or "-cgu." in path:
                    # Compiler-only prologue/epilogue code has no source line.
                    if not registers and not (pc == start and mechanical(op)):
                        issue = "missing source at " + pc
                else:
                    files.add(path)
                    if not re.match("[1-9]", line) and name not in known and not registers:
                        issue = "unresolved inline site at " + pc
    return sorted(files), issue


def inventories(elf, out, prefix, rows, changed):
    reader = Reader(elf, prefix)
    types = Types(elf)
    selected = {pc for name in changed for pc, _ in rows.get(name, ())}
    groups = list(bodies(out / WORK, selected))
    pcs = sorted({pc for _, group, _ in groups for body in group.values() for pc in body})
    # Keep the five independent resolver passes bounded on a large join.
    for i in range(0, len(pcs), 5000):
        reader.lookup(pcs[i:i + 5000])
    result = {}
    for pc, group, issue in groups:
        paths, missing = sources(group, reader.frames)
        evidence = types.inventory(pc)
        if evidence.get("definition"):
            paths = sorted(set(paths) | {evidence["definition"]})
        if issue or missing:
            evidence["issue"] = issue or missing
        result[pc] = dict(files=paths, pcs=sum(map(len, group.values())), helpers=sorted(group.keys() - {pc}),
                          **evidence)
    return result
