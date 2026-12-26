#!/usr/bin/env python3
"""Check source budgets in the worktree or between two Git trees. See gate.md."""
import argparse
from collections import Counter
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

LOCK = Path("scripts/idiom.lock")
TARGET = "riscv32imc-unknown-none-elf"
FEATURES = ("band-only,display-ssd1677,display-uc8179,display-uc8253,display-uc8279-x3,"
            "display-uc8279-x4,ssd1677-resident,sd-font-catalog,complex-shaping")
CLIPPY = ["cargo", "clippy", "--offline", "--workspace", "--no-default-features", "--lib",
          "--locked", "--target", TARGET, "-Zbuild-std=core,alloc", "--features", FEATURES,
          "--message-format=json", "--", "--cap-lints", "warn"]

# Keep literals as single tokens (we need ABI names and feature names). Block
# comments nest, and a raw string's closing delimiter depends on its opener.
TOKEN = re.compile(
    r"""//[^\n]*|/\*|(?:b|c)?r\#*"|(?:b|c)?"(?:\\.|[^"\\])*" """
    r"""|b?'(?:\\(?:x[\da-fA-F]{2}|u\{[^}]*\}|.)|[^'\\\n])'|r\#\w+|'?\w+|->|::|\n|[^\s\w]""",
    re.X | re.S)
COMMENT = re.compile(r"/\*|\*/")
TEST = re.compile(r'"(?:[^"]*-)?(?:tests?|oracles?|host-publish-observer)(?:-[^"]*)?"')
REASON = re.compile(r"// SAFETY\(unsafe_code\):[ \t]*(\S.{15,})")
OPEN = {"(": ")", "{": "}", "[": "]"}


def token_stream(source):
    # Common case in a single regex pass. Resume after a nested comment
    # or a raw literal without lexing the text inside it.
    if "/*" not in source and not re.search(r'r#*"', source):
        return TOKEN.findall(source)
    out = []
    pos = 0
    while pos < len(source):
        for m in TOKEN.finditer(source, pos):
            t = m[0]
            if t == "/*":
                depth = 1
                for end in COMMENT.finditer(source, m.end()):
                    depth += 1 if end[0] == "/*" else -1
                    if not depth:
                        pos = end.end()
                        break
                else:
                    raise ValueError("unclosed comment")
                out.extend(["\n"] * source.count("\n", m.start(), pos))
                break
            if t[0] in "bcr" and t.endswith('"') and not t.startswith(('b"', 'c"')):
                suffix = '"' + '#' * t.count('#')
                pos = source.index(suffix, m.end()) + len(suffix)
                out.append(source[m.start():pos])
                break
            out.append(t)
        else:
            break
    return out


def lex(source):
    tokens, lines, pairs, stack = [], [], {}, []
    line = 1
    for t in token_stream(source):
        if t == "\n":
            line += 1
            continue
        if t in OPEN:
            stack.append(len(tokens))
        elif t in ")]}":
            if not stack or OPEN[tokens[stack[-1]]] != t:
                raise ValueError(f"unbalanced delimiter at line {line}")
            pairs[stack.pop()] = len(tokens)
        elif t[0] == "/" and t.startswith("//"):
            continue
        elif "\n" in t:
            line += t.count("\n")
        tokens.append(t)
        lines.append(line)
    if stack:
        raise ValueError(f"unclosed delimiter at line {lines[stack[-1]]}")
    return tokens, lines, pairs


def fields(ts, pairs, start, counts):
    # Find the tuple or record body, skipping generics and where clauses.
    depth = 0
    i = start
    while i < len(ts):
        t = ts[i]
        if not depth and t in (";", "{", "("):
            break
        if t == "<":
            depth += 1
        elif t == ">":
            depth -= 1
        i = pairs.get(i, i) + 1
    if i == len(ts) or ts[i] == ";":
        return
    end = pairs[i]
    start = i = i + 1
    while i <= end:
        t = ts[i]
        if i == end or (t == "," and not depth):
            field = ts[start:i]
            if "fn" in field:
                counts["fn_fields"] += 1
            elif any(field[j + 1] in ("mut", "const")
                     for j in range(len(field) - 1) if field[j] == "*"):
                counts["raw_fields"] += 1
            start = i + 1
        elif t == "<":
            depth += 1
        elif t == ">":
            depth -= 1
        i = pairs.get(i, i) + 1


def positive_test(ts, pairs, start, end, positive=True):
    i = start
    while i < end:
        if ts[i:i + 2] == ["not", "("]:
            stop = pairs[i + 1]
            if positive_test(ts, pairs, i + 2, stop, not positive):
                return True
            i = stop
        elif positive and ts[i:i + 2] == ["feature", "="] and TEST.fullmatch(ts[i + 2]):
            return True
        i += 1
    return False


def item_end(ts, pairs, i):
    # Skip parameter lists, attributes and expressions nested in delimiters.
    while i < len(ts):
        if ts[i] in (";", ",", "}"):
            return i
        if ts[i] == "{":
            return pairs[i]
        i = pairs.get(i, i) + 1
    return len(ts) - 1


def modules(ts, pairs):
    """External modules with adjacent cfg and path attributes."""
    closing = {end: start for start, end in pairs.items()}
    for i, t in enumerate(ts):
        if t != "mod" or ts[i + 2:i + 3] != [";"]:
            continue
        path = None
        gated = False
        j = i - 1
        if j >= 0 and ts[j] == ")":
            j = closing[j] - 1
        if j >= 0 and ts[j] == "pub":
            j -= 1
        while j >= 0 and ts[j] == "]":
            start = closing[j] + 1
            if ts[start:start + 2] == ["path", "="]:
                path = ts[start + 2].strip('"')
            if ts[start] == "cfg":
                gated |= positive_test(ts, pairs, start, j)
            j = start - 3
        yield ts[i + 1], path, gated


def children(path, mods, files):
    parent = Path(path)
    root = parent.parent if parent.stem in ("lib", "main", "mod") else parent.with_suffix("")
    for name, override, gated in mods:
        candidates = ([parent.parent / override] if override else
                      [root / (name + ".rs"), root / name / "mod.rs"])
        for candidate in candidates:
            child = os.path.normpath(candidate)
            if child in files:
                yield child, gated
                break


def scan(source):
    ts, lines, pairs = lex(source)
    counts = Counter()
    unsafe_lines, test_lines = set(), set()
    for i, t in enumerate(ts):
        if t == "unsafe":
            counts["unsafe"] += 1
            k = i + 1
            if ts[k:k + 1] == ["extern"]:
                k += 1
                if k < len(ts) and ts[k].startswith('"'):
                    k += 1
            kind = {"impl": "impls", "trait": "traits", "fn": "functions",
                    "{": "blocks" if k == i + 1 else "extern_blocks"}.get(
                        ts[k] if k < len(ts) else "", "other")
            if kind == "functions" and ts[k + 1:k + 2] == ["("]:
                kind = "fn_types"
            counts["unsafe_" + kind] += 1
            if kind == "blocks":
                end = pairs[k]
                unsafe_lines.update(lines[k + 1:end])
                counts["largest_block"] = max(counts["largest_block"], end - k - 1)
                counts["unsafe_statements"] += ts[k + 1:end].count(";")
        elif t == "struct":
            fields(ts, pairs, i + 2, counts)
        elif t == "extern" and ts[i + 1:i + 3] == ['"C"', "fn"]:
            if i + 3 < len(ts) and ts[i + 3] != "(":
                counts["extern_c_fns"] += 1
        elif t == "#" and ts[i + 1:i + 2] == ["["]:
            end = pairs[i + 1]
            attr = ts[i + 2:end]
            if any(name in attr for name in ("no_mangle", "export_name")):
                counts["exports"] += 1
            if attr[:1] == ["cfg"] and positive_test(ts, pairs, i + 3, end):
                last = item_end(ts, pairs, end + 1)
                test_lines.update(lines[i:last + 1])
    counts["unsafe_lines"] = len(unsafe_lines)
    # Only a file-level unconditional attribute protects the whole file.
    i = 0
    while ts[i:i + 3] == ["#", "!", "["]:
        end = pairs[i + 2]
        if ts[i + 3] == "cfg" and positive_test(ts, pairs, i + 4, end):
            test_lines.update(lines)
        if ts[i + 3:i + 7] == ["forbid", "(", "unsafe_code", ")"]:
            counts["forbid"] = 1
        i = end + 1
    counts["test_lines"] = len(test_lines)
    if reason := REASON.match(source.removeprefix("#![allow(unsafe_code)]\n")):
        counts["reason"] = reason[1]
    row = {k: v for k, v in counts.items() if v}
    return row, list(modules(ts, pairs)) if "mod" in ts else [], len(set(lines))


def dependencies(manifests):
    # Include optional and target-specific production dependencies even when
    # the C3 profile leaves them disabled. Cargo aliases use the package name.
    workspace = manifests["rust/Cargo.toml"]["workspace"].get("dependencies", {})
    crates = {m["package"]["name"]: m for path, m in manifests.items()
              if path.startswith("rust/crates/")}
    edges = {}
    for name, manifest in crates.items():
        uses = set()
        for section in [manifest, *manifest.get("target", {}).values()]:
            for alias, spec in section.get("dependencies", {}).items():
                if isinstance(spec, dict) and spec.get("workspace"):
                    spec = workspace[alias]
                package = spec.get("package", alias) if isinstance(spec, dict) else alias
                if package in crates:
                    uses.add(package)
        edges[name] = sorted(uses)
    return edges


def git(*args, data=None):
    return subprocess.check_output(["git", *args], input=data)


def sources(revision, cache):
    if not revision:
        paths = git("ls-files", "-co", "--exclude-standard", "-z", "--", "*.rs",
                    "rust/Cargo.toml", "rust/crates/*Cargo.toml").decode().split("\0")
        for name in sorted(set(paths) - {""}):
            if Path(name).is_file():
                yield name, Path(name).read_text(encoding="utf-8")
        return
    commit = git("rev-parse", "--verify", "--end-of-options", revision + "^{commit}").strip()
    paths = {}
    for row in git("ls-tree", "-rz", commit).split(b"\0")[:-1]:
        header, path = row.split(b"\t", 1)
        name = path.decode()
        if name.endswith(".rs") or (name.startswith("rust/") and name.endswith("/Cargo.toml")
                                    and not name.startswith("rust/vendor/")):
            paths[name] = header.split()[2]
    missing = set(paths.values()) - cache.keys()
    blobs = io.BytesIO(git("cat-file", "--batch", data=b"".join(h + b"\n" for h in missing)))
    for _ in missing:
        oid, kind, length = blobs.readline().split()
        if kind != b"blob":
            raise ValueError("expected a Git blob")
        cache[oid] = blobs.read(int(length)).decode()
        blobs.read(1)
    for name, oid in paths.items():
        yield name, cache[oid]


def snapshot(revision=None, cache=None, measured=None):
    manifests, files, modules_by_file, lengths = {}, {}, {}, {}
    if measured is None:
        measured = {}
    for path, source in sources(revision, cache):
        if path.endswith("/Cargo.toml"):
            manifests[path] = tomllib.loads(source)
            continue
        if source not in measured:
            try:
                measured[source] = scan(source)
            except ValueError as error:
                raise ValueError(f"{path}: {error}") from error
        files[path], modules_by_file[path], lengths[path] = measured[source]
    # An out-of-line module inherits the condition on its declaration.
    graph = {path: list(children(path, mods, files)) for path, mods in modules_by_file.items()}
    pending = [child for edges in graph.values() for child, gated in edges if gated]
    seen = set()
    while pending:
        child = pending.pop()
        if child not in seen:
            seen.add(child)
            files[child] = dict(files[child], test_lines=lengths[child])
            pending.extend(name for name, _ in graph[child])
    return {"files": files, "crates": dependencies(manifests)}


def clippy_counts(lines):
    counts = Counter()
    finished = False
    for line in lines:
        event = json.loads(line)
        if event["reason"] == "compiler-message":
            message = event["message"]
            name = (message.get("code") or {}).get("code", "")
            if message["level"] == "error":
                raise ValueError("Clippy reported a compiler error")
            if name.startswith("clippy::"):
                counts[name] += 1
        elif event["reason"] == "build-finished":
            finished = event["success"]
    if not finished:
        raise ValueError("incomplete or failed Clippy run")
    return dict(sorted(counts.items()))


def totals(tree):
    total = Counter()
    for counts in tree["files"].values():
        total.update({k: v for k, v in counts.items() if k != "reason"})
        total["reasons"] += int("reason" in counts)
    total["largest_block"] = max((r.get("largest_block", 0) for r in tree["files"].values()), default=0)
    total["files"] = len(tree["files"])
    total["edges"] = sum(map(len, tree["crates"].values()))
    if "clippy" in tree:
        total["clippy"] = sum(tree["clippy"].values())
    return dict(sorted(total.items()))


def violations(old, new):
    # A split can move code to a new file, but cannot increase the overall
    # budget. Exports and callback fields cannot move to a new file at all.
    before_total, after_total = totals(old), totals(new)
    for path, row in new["files"].items():
        before = old["files"].get(path)
        if before is None:
            if not (row.get("forbid") or row.get("reason")):
                yield f"{path}: new file needs #![forbid(unsafe_code)] or a safety reason"
            for key, value in row.items():
                if key in ("reason", "forbid"):
                    continue
                if key in ("exports", "extern_c_fns", "fn_fields"):
                    yield f"{path}: {key} 0 -> {value}"
                elif after_total[key] > before_total.get(key, 0):
                    yield f"{path}: total {key} {before_total.get(key, 0)} -> {after_total[key]}"
            continue
        if before.get("forbid") and not row.get("forbid"):
            yield f"{path}: lost #![forbid(unsafe_code)]"
        if before.get("reason") and not (row.get("reason") or row.get("forbid")):
            yield f"{path}: lost safety reason"
        for key, value in row.items():
            if key not in ("reason", "forbid") and value > before.get(key, 0):
                yield f"{path}: {key} {before.get(key, 0)} -> {value}"
    for crate, uses in new["crates"].items():
        for dep in sorted(set(uses) - set(old["crates"].get(crate, []))):
            yield f"{crate}: new dependency on {dep}"
    for lint, count in new.get("clippy", {}).items():
        limit = old["clippy"].get(lint, 0)
        if count > limit:
            yield f"{lint}: {limit} -> {count}"


def report(old, new, errors, as_json):
    if as_json:
        print(json.dumps({"before": dict(old, total=totals(old)),
                          "after": dict(new, total=totals(new)), "errors": errors}, sort_keys=True))
        return
    for label, tree in (("before", old), ("after", new)):
        for path, row in sorted(tree["files"].items()):
            if label == "after" or row != new["files"].get(path):
                print(label, path, *(f"{k}={v}" for k, v in sorted(row.items())))
        for name, deps in sorted(tree["crates"].items()):
            print(label, name, "uses", *deps)
        for lint, value in tree.get("clippy", {}).items():
            print(label, lint, value)
        print(label, "total", *(f"{k}={v}" for k, v in totals(tree).items()))
    for error in errors:
        print(error, file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for action in ("check", "update", "compare"):
        cmd = commands.add_parser(action)
        cmd.add_argument("--json", action="store_true")
        cmd.add_argument("--clippy", type=Path, help="Cargo JSON lines for this tree")
        if action == "compare":
            cmd.add_argument("base")
            cmd.add_argument("head")
            cmd.add_argument("--base-clippy", type=Path)
        else:
            cmd.add_argument("--lock", type=Path, default=LOCK)
    args = parser.parse_args()
    if args.action == "compare":
        if bool(args.clippy) != bool(args.base_clippy):
            parser.error("compare needs both Clippy reports or neither")
        cache, measured = {}, {}
        old = snapshot(args.base, cache, measured)
        new = snapshot(args.head, cache, measured)
        if args.base_clippy:
            old["clippy"] = clippy_counts(args.base_clippy.read_bytes().splitlines())
    else:
        new = snapshot()
        old = None
        if args.lock.exists() or args.action == "check":
            old = json.loads(args.lock.read_text(encoding="utf-8"))
            if not args.clippy and args.action == "check":
                del old["clippy"]
    if args.clippy:
        new["clippy"] = clippy_counts(args.clippy.read_bytes().splitlines())
    elif args.action == "update":
        output = subprocess.check_output(CLIPPY, cwd="rust", env=dict(os.environ, RUSTC_BOOTSTRAP="1"))
        new["clippy"] = clippy_counts(output.splitlines())
    if old is None:
        old = new
    errors = list(violations(old, new))
    if args.action == "check" and not errors and old != new:
        errors.append("counts changed, run idiom_ratchet.py update and commit the lock")
    if args.action == "update" and not errors:
        # One sparse row per file makes a decrease easy to review.
        rows = [f'    {json.dumps(k)}: {json.dumps(v, sort_keys=True)}'
                for k, v in sorted(new["files"].items())]
        prefix = json.dumps({"crates": new["crates"], "clippy": new["clippy"]},
                            sort_keys=True, indent=2)
        args.lock.write_text(prefix[:-2] + ',\n  "files": {\n' + ',\n'.join(rows) + '\n  }\n}\n')
    report(old, new, errors, args.json)
    return int(bool(errors))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"idiom ratchet: {error}")
