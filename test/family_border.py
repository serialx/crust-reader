"""Check a moved family's declarations against the production inventory."""
from collections import Counter
import csv
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import idiom_ratchet as ratchet

SESSION = "session adapters"
SAFE = "safe family"
OTHER = "earlier family and shared kit"
BASE = ("unsafe", "exports", "imports", "gates")
GROUP = BASE + ("unsafe_statements", "unsafe_lines")
WITH_BARE = GROUP + ("bare_ops",)


def subject(tokens, ends, start):
    # Look past other attributes and restricted visibility to the declaration.
    while tokens[start:start + 2] == ["#", "["]:
        start = ends[start + 1] + 1
    if tokens[start] == "pub":
        start += 1
        if tokens[start] == "(":
            start = ends[start] + 1
    if tokens[start:start + 2] == ["unsafe", "fn"]:
        start += 1
    if tokens[start] in ("fn", "mod", "trait", "struct", "type", "enum"):
        return " ".join(tokens[start:start + 2])
    return "".join(tokens[start:start + 10]).split(";")[0]


def gates(source):
    """Attach each cfg to its subject. A line-number shift alone is harmless."""
    tokens, _, ends = ratchet.lex(source)
    owner, until = "", -1
    for i, token in enumerate(tokens):
        if token == "fn" and i > until and tokens[i + 1] != "(":
            for j in range(i + 2, len(tokens)):
                if tokens[j] in ("{", ";"):
                    owner, until = tokens[i + 1] + "/", ends.get(j, j)
                    break
        if token == "#" and tokens[i + 1:i + 2] == ["["] and tokens[i + 2] in ("cfg", "cfg_attr"):
            end = ends[i + 1]
            condition = tokens[i + 3:end]
        elif token == "cfg" and tokens[i:i + 3] == ["cfg", "!", "("]:
            end = ends[i + 2]
            condition = tokens[i + 3:end]
        else:
            continue
        if any(t == "test" or 'test"' in t or 'compare"' in t for t in condition):
            item = subject(tokens, ends, end + 1) if token == "#" else "cfg!"
            yield "".join(condition) + ":" + (owner if i < until else "") + item


def bare_operations(lines, crates):
    """Use the ratchet's C3 invocation, splitting its E0133 totals by primary span."""
    totals = Counter()
    ratchet.clippy_counts(lines, operations=totals, crates=crates)
    if not {"xp-ffi", "xp-ui"} <= totals.keys():
        raise ValueError("missing Files compiler diagnostics")
    counts = Counter()
    for line in lines:
        msg = json.loads(line).get("message", {})
        if (msg.get("code") or {}).get("code") == "E0133":
            primary, = (span for span in msg["spans"] if span["is_primary"])
            path = (ROOT / "rust" / primary["file_name"]).resolve()
            counts[path.relative_to(ROOT).as_posix()] += 1
    if sum(counts.values()) != sum(totals.values()):
        raise ValueError("unattributed bare operation")
    return counts


def table(path, key, fields):
    with path.open(newline="") as stream:
        rows = csv.DictReader(stream, delimiter="\t", quoting=csv.QUOTE_NONE)
        if sorted(rows.fieldnames or []) != sorted(fields):
            raise ValueError(f"{path}: wrong columns")
        result = {}
        for row in rows:
            if None in row or not all(value and value.strip() for value in row.values()):
                raise ValueError(f"{path}:{rows.line_num}: incomplete row")
            if row[key] in result:
                raise ValueError(f"{path}: duplicate {row[key]}")
            result[row[key]] = row
        return result


def compare(label, actual, expected, fields):
    for field in fields:
        if actual[field] != int(expected[field]):
            raise ValueError(f"{label}: {field} is {actual[field]}, expected {expected[field]}")


def members(files, groups):
    found = {}
    for path in files:
        for group, prefixes in groups.items():
            if path.startswith(prefixes):
                if path in found:
                    raise ValueError(f"{path}: ambiguous group")
                found[path] = group
    return found


def check(folder, files, bare, *, groups, callers, kernel_count, ceilings, source, excluded=()):
    fields = GROUP if bare is None else WITH_BARE
    kernel_fields = BASE if bare is None else WITH_BARE
    scope = table(folder / "scope.tsv", "path", ("path", "group", "gate_items"))
    bodies = table(folder / "kernels.tsv", "path",
                   ("path", "class", "duty", "callers", "gate_items", *kernel_fields))
    limits = table(folder / "limits.tsv", "group", ("group", *fields))
    if limits.keys() != ceilings.keys():
        raise ValueError("missing or unknown group limit")
    expected = members(files.keys() - set(excluded), groups)
    if expected.keys() != scope.keys():
        raise ValueError(f"missing or undeclared path: {sorted(expected.keys() ^ scope.keys())}")
    if len(bodies) != kernel_count:
        raise ValueError("missing or unexpected kernel row")
    # A kernel may also be a member. Its line items are checked exactly once,
    # and a kernel contract never adds a second copy to the family or project.
    counts = {}
    for path in sorted(scope.keys() | bodies.keys()):
        if path not in files:
            raise ValueError(f"{path}: missing from production inventory")
        gates_here = list(gates(source(path)))
        for manifest in (scope, bodies):
            if path in manifest and manifest[path]["gate_items"] != (" | ".join(gates_here) or "-"):
                raise ValueError(f"{path}: moved or changed test gate")
        counts[path] = Counter({key: files[path].get(key, 0) for key in fields})
        counts[path]["gates"] = len(gates_here)
        if bare is not None:
            counts[path]["bare_ops"] = bare.get(path, 0)
    for path, row in scope.items():
        if row["group"] != expected[path]:
            raise ValueError(f"{path}: expected {expected[path]}")
    for path, row in bodies.items():
        unknown = set(row["callers"].split(", ")) - callers
        if unknown:
            raise ValueError(f"{path}: unknown kernel caller {sorted(unknown)}")
        compare(path, counts[path], row, kernel_fields)
    print("scope", *fields, sep="\t")
    for group, top in ceilings.items():
        total = Counter()
        for path, member in expected.items():
            if group == "broad" or member == group:
                total.update(counts[path])
        print(group, *(total[key] for key in fields), sep="\t")
        for field, cap in zip(fields, top, strict=True):
            if int(limits[group][field]) > cap:
                raise ValueError(f"{group}: raised limit for {field}")
        compare(group, total, limits[group], fields)
    print("kernel", *kernel_fields, sep="\t")
    for path in bodies:
        print(path, *(counts[path][k] for k in kernel_fields), sep="\t")


def run(folder, config, *, compiler=False):
    inventory = {}
    production = ratchet.snapshot(inventory=inventory)["production"]
    files = ratchet.with_import_counts(production, inventory)["files"]
    try:
        bare = None
        if compiler:
            output = subprocess.check_output(ratchet.CLIPPY, cwd=ROOT / "rust",
                                             env=dict(os.environ, RUSTC_BOOTSTRAP="1"))
            bare = bare_operations(output.splitlines(), production["crates"])
        check(folder, files, bare, **config, source=lambda path: (ROOT / path).read_text())
    except ValueError as error:
        raise SystemExit(str(error)) from error
