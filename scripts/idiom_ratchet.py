#!/usr/bin/env python3
"""Check source budgets in the worktree or between two Git trees. See gate.md."""
import argparse
import ast
import configparser
from collections import Counter, defaultdict
from fnmatch import fnmatchcase
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

if __package__:
    from . import border_budget as budget
    from .rust_ports import export_callers as callers
else:
    import border_budget as budget
    from rust_ports import export_callers as callers

LOCK = Path("scripts/idiom.lock")
TARGET = "riscv32imc-unknown-none-elf"
FEATURES = ("band-only,display-ssd1677,display-uc8179,display-uc8253,display-uc8279-x3,"
            "display-uc8279-x4,ssd1677-resident,sd-font-catalog,complex-shaping")
CLIPPY = ["cargo", "clippy", "--offline", "--workspace", "--exclude", "crust-sim", "--no-default-features", "--lib",
          "--locked", "--target", TARGET, "-Zbuild-std=core,alloc", "--features", FEATURES,
          "--message-format=json", "--", "--cap-lints", "warn", "--force-warn", "unsafe_op_in_unsafe_fn"]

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


def fields(ts, pairs, start, counts, record):
    owner = ts[start - 1]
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
                record("fn_fields", [owner, *field])
            elif any(field[j + 1] in ("mut", "const")
                     for j in range(len(field) - 1) if field[j] == "*"):
                counts["raw_fields"] += 1
                record("raw_fields", [owner, *field])
            start = i + 1
        elif t == "<":
            depth += 1
        elif t == ">":
            depth -= 1
        i = pairs.get(i, i) + 1


def positive_test(expr, positive=True):
    """Is a test or oracle feature mentioned outside an odd number of negations?"""
    if expr[:2] == ["not", "("]:
        return positive_test(expr[2:-1], not positive)
    if expr[:2] in (["any", "("], ["all", "("]):
        return any(positive_test(part, positive) for part in arguments(expr[2:-1]))
    return positive and expr[:2] == ["feature", "="] and bool(TEST.fullmatch(expr[2]))


def test_condition(expr):
    return positive_test(expr) and condition(expr, None) is False


def item_end(ts, pairs, i, *, declarations=False):
    # Skip parameter lists, attributes and expressions nested in delimiters.
    # Named functions can have commas in generics and where clauses.
    function = False
    while i < len(ts):
        if declarations and ts[i] == "fn" and i + 1 < len(ts) and ts[i + 1] != "(":
            function = True
        if ts[i] in (";", "}") or (ts[i] == "," and not function):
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
                gated |= test_condition(ts[start + 2:j - 1])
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


def guarded_end(ts, pairs, start):
    """End of a cfg subject, including braces in a statement's condition."""
    while ts[start:start + 2] == ["#", "["]:
        start = pairs[start + 1] + 1
    if start >= len(ts):
        return start
    if ts[start] in ("let", "return"):
        i = start
        while i < len(ts) and ts[i] not in (";", "}") and (ts[start] == "let" or ts[i] != ","):
            i = pairs.get(i, i) + 1
        return i
    if ts[start] in ("if", "while", "for", "match"):
        i = start + 1
        while i < len(ts) and ts[i] not in (";", "}"):
            if ts[i] == "{":
                end = pairs[i]
                # An unsafe expression or a destructuring pattern can
                # precede the body. Include all branches of an if.
                if ts[end + 1:end + 2] == ["else"]:
                    return guarded_end(ts, pairs, end + 2)
                if ts[i - 1] not in ("unsafe", "if", "match", "while", "in", "=") and (
                        end + 1 == len(ts) or ts[end + 1] not in ("=", "in", ".", "?")):
                    return end
            i = pairs.get(i, i) + 1
        return i
    # Commas in generic parameters and where clauses do not end an item.
    i = start
    if ts[i] == "pub":
        i += 1
        if ts[i] == "(":
            i = pairs[i] + 1
    if ts[i] == "unsafe":
        i += 1
    if ts[i] in ("impl", "trait", "struct", "enum", "union", "type"):
        while i < len(ts) and ts[i] not in (";", "{", "}"):
            i = pairs.get(i, i) + 1
        return pairs.get(i, i)
    end = item_end(ts, pairs, start, declarations=True)
    # A braced pattern belongs to the same match arm as its expression.
    if ts[end + 1:end + 3] == ["=", ">"]:
        return guarded_end(ts, pairs, end + 3)
    return end


def unsafe_guards(ts, lines, pairs, attributes, positions):
    """Save enclosing cfg expressions until the Cargo walk knows the owners."""
    if not attributes or not positions:
        return {}
    # Attributes inside a macro's input or template need not survive expansion.
    macros = [(i, end) for i, end in pairs.items() if i >= 2 and
              ((ts[i - 1] == "!" and ts[i - 2] != "#") or
               (i >= 3 and ts[i - 3:i - 1] == ["macro_rules", "!"]))]
    guards = defaultdict(list)
    for i, bracket in attributes:
        if any(a < i < b for a, b in macros):
            continue
        end = pairs[bracket]
        if bracket == i + 2:  # Inner attribute on the file or enclosing block.
            start, stop = next(((a, b) for a, b in pairs.items() if a < i < b), (0, len(ts)))
        else:
            start = i
            while start and ts[start - 1] == "]":
                opening = next(a for a, b in pairs.items() if b == start - 1)
                if not opening or ts[opening - 1] != "#":
                    break
                start = opening - 1
            stop = guarded_end(ts, pairs, end + 1)
        expr = ts[bracket + 3:end - 1]
        for pos, index in positions:
            if start <= pos <= stop:
                guards[index].append((lines[i], expr))
    return guards


def host_sites(guards, owners):
    return frozenset(index for index, attrs in guards.items()
                     if all(any(condition(expr, features) is False for _, expr in attrs)
                            for features in owners))


def scan(source, *, links=False, sites=None, guards=None):
    def record(kind, tokens):
        if sites is not None:
            digest = hashlib.sha256("\0".join(tokens).encode()).hexdigest()
            label = " ".join(tokens[:10])
            if kind == "exports" and "fn" in tokens:
                name = tokens.index("fn") + 1
                if name < len(tokens):
                    label = tokens[name] + " " + label
            sites.append((kind, label, digest))

    ts, lines, pairs = lex(source)
    attributes, positions = [], []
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
            if sites is not None:
                positions.append((i, len(sites)))
                end = item_end(ts, pairs, i, declarations=True)
                record("unsafe", ts[i:end + 1])
            if kind == "blocks":
                end = pairs[k]
                unsafe_lines.update(lines[k + 1:end])
                counts["largest_block"] = max(counts["largest_block"], end - k - 1)
                counts["unsafe_statements"] += ts[k + 1:end].count(";")
        elif t == "struct":
            fields(ts, pairs, i + 2, counts, record)
        elif t == "extern" and sites is not None and (
                ts[i + 1:i + 2] == ["{"] or
                (ts[i + 1:i + 2] and ts[i + 1].startswith('"') and ts[i + 2:i + 3] == ["{"])):
            brace = i + 1 if ts[i + 1] == "{" else i + 2
            start = brace + 1
            while start < pairs[brace]:
                end = item_end(ts, pairs, start, declarations=True)
                decl = ts[start:end + 1]
                if "fn" in decl or "static" in decl:
                    record("imports", ts[i:brace] + decl)
                start = end + 1
        elif t == "extern" and ts[i + 1:i + 3] == ['"C"', "fn"]:
            if i + 3 < len(ts) and ts[i + 3] != "(":
                counts["extern_c_fns"] += 1
                record("extern_c_fns", ts[i:item_end(ts, pairs, i, declarations=True) + 1])
        elif t == "#" and ts[i + 1:i + 2] == ["["]:
            end = pairs[i + 1]
            attr = ts[i + 2:end]
            if attr[:2] == ["cfg", "("]:
                attributes.append((i, i + 1))
            if any(name in attr for name in ("no_mangle", "export_name")):
                counts["exports"] += 1
                record("exports", ts[i:item_end(ts, pairs, end + 1, declarations=True) + 1])
            if attr[:1] == ["cfg"] and test_condition(attr[2:-1]):
                last = item_end(ts, pairs, end + 1)
                test_lines.update(lines[i:last + 1])
        elif t == "#" and ts[i + 1:i + 5] == ["!", "[", "cfg", "("]:
            attributes.append((i, i + 2))
    if guards is not None:
        guards.update(unsafe_guards(ts, lines, pairs, attributes, positions))
    counts["unsafe_lines"] = len(unsafe_lines)
    # Only a file-level unconditional attribute protects the whole file.
    i = 0
    while ts[i:i + 3] == ["#", "!", "["]:
        end = pairs[i + 2]
        if ts[i + 3] == "cfg" and test_condition(ts[i + 5:end - 1]):
            test_lines.update(lines)
        if ts[i + 3:i + 7] == ["forbid", "(", "unsafe_code", ")"]:
            counts["forbid"] = 1
        i = end + 1
    counts["test_lines"] = len(test_lines)
    if reason := REASON.match(source.removeprefix("#![allow(unsafe_code)]\n")):
        counts["reason"] = reason[1]
    row = {k: v for k, v in counts.items() if v}
    result = row, list(modules(ts, pairs)) if "mod" in ts else [], len(set(lines))
    return (*result, source_links(ts, pairs)) if links else result


def dependencies(manifests):
    # Include optional, development, build and target dependencies even when
    # the C3 profile leaves them disabled. Cargo aliases use the package name.
    workspace = manifests["rust/Cargo.toml"]["workspace"].get("dependencies", {})
    crates = {m["package"]["name"]: m for path, m in manifests.items()
              if path.startswith("rust/crates/")}
    edges = {}
    for name, manifest in crates.items():
        uses = set()
        sections = [manifest, *manifest.get("target", {}).values()]
        for deps in ("dependencies", "build-dependencies", "dev-dependencies"):
            for alias, spec in (item for section in sections for item in section.get(deps, {}).items()):
                if isinstance(spec, dict) and spec.get("workspace"):
                    spec = workspace[alias]
                package = spec.get("package", alias) if isinstance(spec, dict) else alias
                if package in crates:
                    uses.add(package)
        edges[name] = sorted(uses)
    return edges


# Read these from each revision. Never import a build script from the tree
# being compared or use this checkout's feature list to classify another tree.
BUILD = "scripts/build_rust.py"
PANELS = "scripts/rust_display_features.py"
PIO = "platformio.ini"
INPUTS = {BUILD, PANELS, PIO}
VERSION = 2


def archive(inputs):
    config = configparser.ConfigParser(interpolation=None, strict=False)
    config.read_string(inputs[PIO])
    if BUILD not in inputs[PIO]:
        raise ValueError("PlatformIO is missing the Rust archive hook")
    roots, features, required = set(), set(), set()
    script = ast.parse(inputs[BUILD])
    for node in ast.walk(script):
        if isinstance(node, ast.AugAssign) and isinstance(node.target, ast.Name):
            if node.target.id == "command" and isinstance(node.value, ast.List):
                args = [getattr(arg, "value", None) for arg in node.value.elts]
                if "-p" in args:
                    roots.add(args[args.index("-p") + 1])
        if isinstance(node, (ast.Assign, ast.AugAssign)):
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            if any(isinstance(t, ast.Name) and t.id == "features" for t in targets):
                names = {n.value for n in ast.walk(node.value) if isinstance(n, ast.Constant)}
                features.update(names)
                if node in script.body:
                    required.update(names)
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
            if isinstance(node.func.value, ast.Name) and node.func.value.id == "features":
                if node.func.attr == "append":
                    features.add(ast.literal_eval(node.args[0]))
                elif node.func.attr == "extend":
                    features.update(ast.literal_eval(node.args[0]))
                else:
                    raise ValueError("unrecognized feature operation in " + BUILD)
    if len(roots) != 1 or None in roots:
        raise ValueError("expected one Cargo archive package in " + BUILD)
    # The panel selector emits display-<driver>, plus individual SDK switches.
    for node in ast.walk(ast.parse(inputs.get(PANELS, ""))):
        if isinstance(node, ast.Assign) and any(
                isinstance(t, ast.Name) and t.id == "DRIVERS" for t in node.targets):
            features.update("display-" + name for name in ast.literal_eval(node.value).values())
        if isinstance(node, ast.List):
            for item in node.elts:
                if isinstance(item, ast.Constant) and isinstance(item.value, str):
                    if re.fullmatch("[a-z][a-z0-9-]+", item.value):
                        features.add(item.value)
    return roots.pop(), features, required, config


def platform_sources(config, files):
    base = config.get("platformio", "src_dir", fallback="src")
    if "$" in base or Path(base).is_absolute():
        raise ValueError("unresolved PlatformIO source directory " + base)
    # Take the union across boards. Each filter is ordered relative to src_dir.
    filters = [config[s]["build_src_filter"] for s in config if "build_src_filter" in config[s]]
    for rule in filters or ["+<*>"]:
        selected = set()
        for sign, pattern in re.findall(r"([+-])<([^>]+)>", rule):
            glob = os.path.normpath(Path(base) / pattern)
            matches = {p for p in files if fnmatchcase(p, glob) or p.startswith(glob.rstrip("/") + "/")}
            if sign == "+":
                selected.update(matches)
            else:
                selected.difference_update(matches)
        yield from selected


def cargo_inputs(manifests, package, features, *, required=False):
    workspace = manifests["rust/Cargo.toml"]["workspace"]
    members = {p for p in manifests if any(fnmatchcase(str(Path(p).parent), "rust/" + pattern)
                                          for pattern in workspace["members"])}
    root, = (p for p in members if manifests[p]["package"]["name"] == package)
    # Follow local dependency paths, including vendored crates and implicit
    # workspace members. Forward feature aliases until the union stabilizes.
    enabled = {root: set(features)}
    pending = [root]
    while pending:
        path = pending.pop()
        manifest = manifests[path]
        names = enabled[path]
        aliases = manifest.get("features", {})
        if path == root and "default" in aliases:
            names.add("default")
        while extra := {v for k in names for v in aliases.get(k, [])} - names:
            names.update(extra)
        sections = [manifest]
        if not required:
            sections.extend(manifest.get("target", {}).values())
        for section in sections:
            for alias, spec in section.get("dependencies", {}).items():
                if not isinstance(spec, dict):
                    continue
                parent = Path(path).parent
                if spec.get("workspace"):
                    parent = Path("rust")
                    inherited = workspace["dependencies"][alias]
                    if not isinstance(inherited, dict):
                        continue
                    inherited_names = [*inherited.get("features", []), *spec.get("features", [])]
                    spec = {**inherited, **spec, "features": inherited_names}
                if "path" not in spec:
                    continue
                dep = os.path.normpath(parent / spec["path"] / "Cargo.toml")
                children = set(spec.get("features", []))
                children.update(v.split("/", 1)[1] for v in names if v.startswith((alias + "/", alias + "?/")))
                if spec.get("default-features", True) and "default" in manifests[dep].get("features", {}):
                    children.add("default")
                if spec.get("optional") and alias not in names and "dep:" + alias not in names and not any(
                        v.startswith(alias + "/") for v in names):
                    continue
                if dep not in enabled or children - enabled[dep]:
                    enabled.setdefault(dep, set()).update(children)
                    pending.append(dep)
    return enabled


def condition(expr, features):
    # Three values: false on every firmware target, true on all, or possible.
    # In particular both sides of a board-dependent feature must be visited.
    if expr and expr[0] in ("any", "all", "not"):
        args = [condition(part, features) for part in arguments(expr[2:-1])]
        if expr[0] == "not":
            return None if args[0] is None else not args[0]
        decisive = expr[0] == "any"
        return decisive if decisive in args else None if None in args else not decisive
    if features is None:
        # Test-line accounting uses no board-specific feature or target assumptions.
        if expr == ["test"] or (expr[:2] == ["feature", "="] and TEST.fullmatch(expr[2])):
            return False
        if expr in (["crust_shipping"], ["target_os", "=", '"none"']):
            return True
        return None
    if expr in (["test"], ["unix"], ["windows"]):
        return False
    # Only the separate crust-application package sets this in xp-ffi/build.rs.
    # The Arduino workspace compiles the same source as xp-ffi.
    if expr == ["crust_board"]:
        return False
    # xp-ffi/build.rs selects shipping on every firmware target, including ui_oracle.
    if expr == ["crust_shipping"]:
        return True
    if expr[:2] == ["target_os", "="]:
        return expr[2] == '"none"'
    if expr[:2] == ["target_pointer_width", "="]:
        return expr[2] == '"32"'
    if expr[:2] == ["target_arch", "="] and expr[2] not in ('"xtensa"', '"riscv32"'):
        return False
    if expr[:2] == ["feature", "="]:
        possible, required = features
        name = expr[2].strip('"')
        if name in required:
            return True
        return None if name in possible else False
    return None


def arguments(tokens):
    depth = start = 0
    for i, t in enumerate(tokens):
        if t == "," and not depth:
            yield tokens[start:i]
            start = i + 1
        depth += (t == "(") - (t == ")")
    if start < len(tokens):
        yield tokens[start:]


def source_links(ts, pairs):
    """Keep conditions until we know the Cargo feature set of the caller."""
    closing = {end: start for start, end in pairs.items()}

    def attributes(i):
        j = i - 1
        if j >= 0 and ts[j] == ")":
            j = closing[j] - 1
        if j >= 0 and ts[j] == "pub":
            j -= 1
        while j >= 0 and ts[j] == "]" and closing[j] and ts[closing[j] - 1] == "#":
            yield ts[closing[j] + 1:j]
            j = closing[j] - 2

    gates, links, inline = [], [], []
    for i, t in enumerate(ts):
        if t == "#" and ts[i + 1:i + 4] == ["!", "[", "cfg"] and not any(
                start < i < end and ts[start] == "{" for start, end in pairs.items()):
            gates.append(ts[i + 5:pairs[i + 2] - 1])
        if t != "mod" and (t != "include" or ts[i + 1:i + 3] != ["!", "("]):
            continue
        while inline and inline[-1][0] < i:
            inline.pop()
        attrs = list(attributes(i))
        if t == "mod" and ts[i + 2:i + 3] == ["{"]:
            inline.append((pairs[i + 2], ts[i + 1], attrs))
            continue
        if t == "include":
            arg = ts[i + 3:pairs[i + 2]]
            if arg[:5] == ["concat", "!", "(", "env", "!"] and '"OUT_DIR"' in arg:
                continue  # Generated build output, outside the Git source inventory.
            if len(arg) != 1 or not arg[0].startswith('"'):
                name = None
            else:
                name = arg[0]
        elif ts[i + 2:i + 3] == [";"]:
            name = ts[i + 1]
        else:
            continue
        links.append((name, attrs, [(n, a) for _, n, a in inline]))
    return gates, links


def module_paths(path, directory, links, features, files):
    parent = Path(path).parent
    for name, attrs, inline in links:
        if name is None:
            raise ValueError(f"{path}: unresolved include! source")
        folder = directory
        possible = True
        for component, outer in inline:
            folder /= component
            attrs = attrs + [a for a in outer if a[0] == "cfg"]
        overrides, ordinary, fallback = [], True, True
        for attr in attrs:
            if attr[0] == "cfg":
                possible &= condition(attr[2:-1], features) is not False
            elif attr[:2] == ["path", "="]:
                overrides.append((attr[2], True))
                ordinary = False
            elif attr[0] == "cfg_attr":
                expr, *rest = arguments(attr[2:-1])
                for item in rest:
                    if item[:2] == ["path", "="]:
                        active = condition(expr, features)
                        overrides.append((item[2], active is not False))
                        fallback &= active is not True
        if name.startswith('"'):
            overrides, ordinary = [(name, True)], False
        for override, active in overrides:
            base = parent if not inline or name.startswith('"') else folder
            target = Path(os.path.normpath(base / override.strip('"')))
            if str(target) in files:
                yield str(target), target.parent, possible and active
        if ordinary:
            for target in (folder / (name + ".rs"), folder / name / "mod.rs"):
                if str(target) in files:
                    yield str(target), folder / name, possible and fallback
                    break


def independent_sources(files, production):
    # Decision 7 keeps two separately measured images during the move. Walk
    # the complete Arduino module graph first. A shared file is always charged
    # to that image, including a #[path] edge across the workspace boundary.
    return {path for path in files if path.startswith(("firmware/", "flash/")) and path not in production}


def scopes(manifests, inputs, files, links, *, owners=None):
    package, features, always, config = archive(inputs)
    crates = cargo_inputs(manifests, package, features)
    required = cargo_inputs(manifests, package, always, required=True)
    # Cargo test targets and our two independent host harnesses are fixtures
    # only if the firmware walk cannot also reach the source.
    fixtures = {p for p in files if p.startswith(("test/", "rust/test/"))}
    for path, manifest in manifests.items():
        name = manifest.get("package", {}).get("name")
        if name in {"crust-app", "crust-platform", "crust-firmware", "crust-sys"}:
            # During the split a library may land before its first firmware caller.
            crates.setdefault(path, set())
        if name == "crust-sim":
            fixtures.update(p for p in files if p.startswith(str(Path(path).parent) + "/"))
    # The old catalog visit bridge (2b18eeb03) has no mod declaration
    # any more. Name just that detached host source, never the directory.
    fixtures.add("rust/crates/xp-ffi/src/app/catalog/client.rs")
    fixtures.add("rust/crates/crust-app/src/catalog/client.rs")
    fixtures.add("rust/crates/crust-app/src/app/catalog/client.rs")
    # share_builtin_tables.py compiles only this encoder for the build host.
    fixtures.add("lib/EpdFont/scripts/train.rs")
    # The host theme writer emits Installed.h from the production theme facts.
    fixtures.add("scripts/theme_view.rs")
    production = set(platform_sources(config, files))
    pending = []
    for path in crates:
        folder = Path(path).parent
        manifest = manifests[path]
        for kind in ("tests", "benches", "examples"):
            fixtures.update(p for p in files if p.startswith(str(folder / kind) + "/"))
        for kind in ("test", "bench", "example"):
            fixtures.update(os.path.normpath(folder / item["path"])
                            for item in manifest.get(kind, []) if "path" in item)
        lib = folder / manifest.get("lib", {}).get("path", "src/lib.rs")
        pending.append((path, str(lib), lib.parent, True))
        build = manifest["package"].get("build", "build.rs")
        if build and str(folder / build) in files:
            pending.append((path, str(folder / build), folder, True))
    seen = set()
    while pending:
        crate, path, directory, shipping = pending.pop()
        if (crate, path, directory, shipping) in seen:
            continue
        seen.add((crate, path, directory, shipping))
        gates, edges = links[path]
        enabled = crates[crate], required.get(crate, set())
        shipping &= all(condition(e, enabled) is not False for e in gates)
        if shipping and owners is not None:
            owners.setdefault(path, {})[crate] = enabled
        (production if shipping else fixtures).add(path)
        for target, parent, active in module_paths(path, directory, edges, enabled, files):
            pending.append((crate, target, parent, shipping and active))
    missing = files.keys() - production - fixtures - independent_sources(files, production)
    if missing:
        raise ValueError("Rust files in neither scope: " + ", ".join(sorted(missing)))
    return production


def git(*args, data=None):
    return subprocess.check_output(["git", *args], input=data)


def sources(revision, cache):
    if not revision:
        paths = git("ls-files", "-co", "--exclude-standard", "-z", "--", "*.rs",
                    "rust/Cargo.toml", "rust/*/Cargo.toml", *INPUTS).decode().split("\0")
        for name in sorted(set(paths) - {""}):
            if Path(name).is_file():
                yield name, Path(name).read_text(encoding="utf-8")
        return
    commit = git("rev-parse", "--verify", "--end-of-options", revision + "^{commit}").strip()
    paths = {}
    for row in git("ls-tree", "-rz", commit).split(b"\0")[:-1]:
        header, path = row.split(b"\t", 1)
        name = path.decode()
        if name in INPUTS or name.endswith(".rs") or (name.startswith("rust/") and name.endswith("/Cargo.toml")):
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


def snapshot(revision=None, cache=None, measured=None, inventory=None):
    manifests, files, modules_by_file, lengths = {}, {}, {}, {}
    inputs, links, guards = {}, {}, {}
    if cache is None:
        cache = {}
    if measured is None:
        measured = {}
    for path, source in sources(revision, cache):
        if path in INPUTS:
            inputs[path] = source
            continue
        if path.endswith("/Cargo.toml"):
            manifests[path] = tomllib.loads(source)
            continue
        if source not in measured:
            try:
                sites, attrs = [], {}
                measured[source] = (scan(source, links=True, sites=sites, guards=attrs), sites, attrs)
            except ValueError as error:
                raise ValueError(f"{path}: {error}") from error
        files[path], modules_by_file[path], lengths[path], links[path] = measured[source][0]
        guards[path] = measured[source][2]
        if inventory is not None:
            inventory[path] = (hashlib.sha256(source.encode()).digest(), measured[source][1])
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
    owners = {}
    firmware = scopes(manifests, inputs, files, links, owners=owners)
    for path in independent_sources(files, firmware):
        files.pop(path)
        if inventory is not None:
            inventory.pop(path)
    host = {}
    for path in firmware:
        if count := files[path].get("unsafe"):
            features = owners[path].values() if path in owners else [(set(), set())]
            host[path] = host_sites(guards[path], features)
            n = len(host[path])
            files[path] = dict(files[path], unsafe_shipping=count - n, unsafe_host=n)
    if inventory is not None:
        roots = {str(Path(p).parent) + "/": m["package"]["name"]
                 for p, m in manifests.items() if p.startswith("rust/crates/")}
        for path in inventory:
            root = max((r for r in roots if path.startswith(r)), key=len, default=None)
            inventory[path] = budget.Source(*inventory[path], roots.get(root, "other"), path in firmware,
                                            host.get(path, frozenset()))
    return {"version": VERSION,
            "production": {"files": {k: v for k, v in files.items() if k in firmware},
                           "crates": dependencies(manifests)},
            "fixtures": {"files": {k: v for k, v in files.items() if k not in firmware}}}


# Descriptive only. These are sites written in the source, not a type check,
# macro expansion, dynamic frequency or an input to the lock.
POINTER_IO = set("""
    read read_unaligned read_volatile write write_unaligned write_volatile
    write_bytes copy copy_nonoverlapping copy_to copy_from copy_to_nonoverlapping
    copy_from_nonoverlapping replace swap swap_nonoverlapping drop_in_place
""".split())
POINTER_MATH = set("""
    add sub offset offset_from offset_from_unsigned byte_add byte_sub
    byte_offset byte_offset_from byte_offset_from_unsigned
""".split())
UNSAFE_API = set("""
    from_raw_parts from_raw_parts_mut from_raw from_ptr from_utf8_unchecked
    from_utf8_unchecked_mut get_unchecked get_unchecked_mut unchecked_add
    unchecked_sub unchecked_mul unchecked_div unchecked_rem unchecked_shl
    unchecked_shr new_unchecked unwrap_unchecked unreachable_unchecked
    assume_init assume_init_read assume_init_ref assume_init_mut assume_init_drop
    zeroed set_len align_to align_to_mut
""".split())


def function_heads(ts, pairs):
    """Named functions only. A foreign declaration can be unsafe implicitly."""
    foreign_end = -1
    for i, token in enumerate(ts):
        if token == "extern":
            j = i + 1
            if j < len(ts) and ts[j].startswith('"'):
                j += 1
            if ts[j:j + 1] == ["{"]:
                foreign_end = pairs[j]
        if token != "fn" or i + 1 == len(ts):
            continue
        name = ts[i + 1]
        if name == "$" and i + 2 < len(ts):
            name += ts[i + 2]
        elif not name.isidentifier() and not name.startswith("r#"):
            continue
        j = i - 1
        if j >= 0 and ts[j].startswith('"'):
            j -= 1
        if j >= 0 and ts[j] == "extern":
            j -= 1
        unsafe = j >= 0 and ts[j] == "unsafe"
        yield i, name, unsafe, i < foreign_end and ts[i - 1] != "safe"


class OperationNames:
    """Small spelling index. Avoid inferring safety from a method's name
    alone when both safe and unsafe definitions exist in the crate."""
    def __init__(self, modules):
        self.modules = modules
        self.safe = set()
        self.unsafe = set()
        self.callbacks = set()
        self.aliases = set()
        self.statics = set()
        self.unions = {}
        self.fields = {}

    def collect(self, path, ts, pairs):
        module = path.parent.name if path.stem == "mod" else path.stem
        for _, name, unsafe, foreign in function_heads(ts, pairs):
            (self.unsafe if unsafe or foreign else self.safe).add(name)
            self.modules.setdefault((module, name), set()).add(unsafe or foreign)
        for i, token in enumerate(ts):
            if token == "type" and ts[i + 2:i + 4] == ["=", "unsafe"]:
                self.aliases.add(ts[i + 1])
            elif token == "static" and ts[i + 1:i + 2] == ["mut"]:
                self.statics.add(ts[i + 2])
            elif token == "union" and ts[i + 2:i + 3] == ["{"]:
                self.unions[ts[i + 1]] = {ts[j - 1] for j in range(i + 3, pairs[i + 2]) if ts[j] == ":"}
            elif token == ":" and i + 1 < len(ts):
                self.fields.setdefault(ts[i - 1], set()).add(ts[i + 1])
                if ts[i + 1] == "unsafe" and "fn" in ts[i + 2:i + 5]:
                    self.callbacks.add(ts[i - 1])


def call_follows(ts, i):
    """Recognize f(), f::<T>() and (owner.callback)()."""
    j = i + 1
    if ts[j:j + 2] == ["::", "<"]:
        depth = 1
        j += 2
        while j < len(ts) and depth:
            depth += (ts[j] == "<") - (ts[j] == ">")
            j += 1
    return ts[j:j + 1] == ["("] or ts[j:j + 2] == [")", "("]


def operation_at(ts, i, names, types, local, references):
    token, prev, following = ts[i], ts[i - 1], ts[i + 1]
    if token == "*":
        # Exclude pointer types, globs and binary multiplication.
        if following in ("mut", "const") or prev in (")", "]", "::"):
            return
        if prev.isidentifier() or prev[0].isdigit():
            if prev not in ("return", "if", "while", "match", "mut", "else", "in", "break"):
                return
        if ts[i + 2:i + 3] == ["."]:
            if ts[i + 3] in references and ts[i + 4:i + 5] != ["("]:
                return
        elif types.get(following) == "&":
            return
        return "dereference"
    if not token.isidentifier():
        return
    if token in names.statics and prev != ".":
        if ts[i - 2:i] not in (["static", "mut"], ["raw", "mut"], ["raw", "const"]):
            return "static_mut"
    if prev == "." and (following != "=" or ts[i + 2:i + 3] == ["="]):
        receiver = ts[i - 2]
        candidates = names.fields.get(receiver, ()) if ts[i - 3] == "." else (types.get(receiver),)
        if any(token in names.unions.get(t, ()) for t in candidates):
            return "union_read"
    if prev == "fn" or not call_follows(ts, i):
        return
    if token in ("transmute", "transmute_copy"):
        return "transmute"
    if ts[i - 2:i] == ["MaybeUninit", "::"] and token == "zeroed":
        return
    if prev == "." or ts[i - 2:i] == ["ptr", "::"]:
        if token in POINTER_MATH:
            return "pointer_arithmetic"
        if token in POINTER_IO and (prev == "::" or token not in ("replace", "swap", "copy")):
            return "pointer_io"
        if token in ("as_ref", "as_mut") and types.get(ts[i - 2]) == "*":
            return "unsafe_call"
    if prev == "::" and names.modules.get((ts[i - 2], token)) == {True}:
        return "unsafe_call"
    if types.get(token) in names.aliases or types.get(token) == "unsafe":
        return "unsafe_call"
    if prev == "." and token in names.callbacks and ts[i + 1:i + 3] == [")", "("]:
        return "unsafe_call"
    if (token in UNSAFE_API or token in local
            or prev != "." and token in names.unsafe and token not in names.safe):
        return "unsafe_call"


def operation_sites(tokens, names, features):
    """Charge each operation once to its innermost site. A site's operations
    also include nested blocks. The totals always use the operation's cfg."""
    ts, lines, pairs = tokens
    bodies, declarations, calls, safe = {}, {}, set(), set()
    for i, name, unsafe, foreign in function_heads(ts, pairs):
        (calls if unsafe or foreign else safe).add(name)
        end = item_end(ts, pairs, i, declarations=True)
        if ts[end] == "}":
            bodies[end] = (i, name, unsafe)
        elif unsafe:
            declarations[i] = name, end
    calls -= safe
    references = {ts[i - 1] for i in range(1, len(ts) - 1) if ts[i:i + 2] == [":", "&"]}

    host_until = len(ts) if not features else -1
    attr_end = -1
    totals = {scope: Counter(tokens=0, functions=0, blocks=0, operations=0)
              for scope in ("host", "product")}
    sites, active = [], []
    function, types = None, {}
    for i, token in enumerate(ts):
        if token == "#" and ts[i + 1:i + 2] == ["["]:
            attr_end = pairs[i + 1]
            if i > host_until and ts[i + 2:i + 4] == ["cfg", "("]:
                if all(condition(ts[i + 4:attr_end - 1], f) is False for f in features):
                    host_until = item_end(ts, pairs, attr_end + 1, declarations=True)
        scope = "host" if i <= host_until else "product"
        counts = totals[scope]
        if token == "unsafe":
            counts["tokens"] += 1
        if i <= attr_end:
            continue
        if i in declarations:
            name, end = declarations[i]
            sites.append(dict(kind="functions", function=name, line=lines[i], end=lines[end],
                              scope=scope, operations=0, direct={}, declaration=True))
            counts["functions"] += 1
        elif token == "{":
            end = pairs[i]
            if end in bodies:
                start, name, unsafe = bodies[end]
                # Nested functions cannot inherit the parent's unsafe context.
                function = (end, name, active, types, function)
                active = []
                types = {ts[j - 1]: ts[j + 1] for j in range(start, i) if ts[j] == ":"}
                if "self" in ts[start:i] and "self" not in types:
                    types["self"] = "&"
                if not unsafe:
                    continue
                kind = "functions"
            elif i and ts[i - 1] == "unsafe":
                start, name, kind = i - 1, function[1] if function else None, "blocks"
            else:
                continue
            site = dict(kind=kind, function=name, line=lines[start], end=lines[end],
                        scope=scope, operations=0, direct=Counter())
            counts[kind] += 1
            sites.append(site)
            active.append((end, site))
        elif token == "}":
            if active and active[-1][0] == i:
                active.pop()
            if function and function[0] == i:
                _, _, active, types, function = function
        elif token == "let":
            j = i + 2 if ts[i + 1] == "mut" else i + 1
            if ts[j + 1] in (":", "="):
                value = ts[j + 2]
                types[ts[j]] = types.get(value, value) if ts[j + 1] == "=" else value
        elif active:
            kind = operation_at(ts, i, names, types, calls, references)
            if kind:
                counts[kind] += 1
                counts["operations"] += 1
                active[-1][1]["direct"][kind] += 1
                for _, site in active:
                    site["operations"] += 1
                    if site["scope"] != scope:
                        site["host_operations"] = site.get("host_operations", 0) + 1
    return totals, sites


def operation_report(revision=None):
    tree = dict(sources(revision, {}))
    manifests = {p: tomllib.loads(s) for p, s in tree.items() if p.endswith("/Cargo.toml")}
    files = {p: lex(s) for p, s in tree.items() if p.endswith(".rs")}
    links = {p: source_links(ts, pairs) for p, (ts, _, pairs) in files.items()}
    owners = {}
    product = scopes(manifests, tree, files, links, owners=owners)

    def crate(path):
        for folder in Path(path).parents:
            manifest = manifests.get(str(folder / "Cargo.toml"), {})
            if "package" in manifest:
                return manifest["package"]["name"]
        return "platformio" if path in product else "fixtures"

    # Match qualified calls across crates by module stem, other calls by
    # crate and file. A fixture cannot change lookup in a production file.
    names, modules = {}, {True: {}, False: {}}
    for path, (ts, _, pairs) in files.items():
        for shipping in ((True, False) if path in product else (False,)):
            key = crate(path), shipping
            names.setdefault(key, OperationNames(modules[shipping])).collect(Path(path), ts, pairs)

    totals, crates, rows = {}, {}, {}
    for path, tokens in sorted(files.items()):
        package = crate(path)
        features = list(owners.get(path, {}).values())
        if path in product and not features:  # PlatformIO source outside the Cargo walk.
            features = [(set(), set())]
        counts, sites = operation_sites(tokens, names[package, path in product], features)
        for scope, values in counts.items():
            for summary in (totals, crates.setdefault(package, {})):
                summary.setdefault(scope, Counter()).update(values)
        rows[path] = dict(crate=package, production=path in product, totals=counts, sites=sites)
    return dict(totals=totals, crates=crates, files=rows)


def rust_items(tokens, pairs):
    """Index local spellings, foreign names and source ranges unavailable in firmware."""
    definitions, imports, skip, fixtures = defaultdict(set), {}, set(), set()
    gated = set()
    macros = set()
    for i, token in enumerate(tokens):
        if token == "use":
            skip.update(range(i, item_end(tokens, pairs, i, declarations=True) + 1))
        if token == "extern":
            brace = i + 1 + int(tokens[i + 1].startswith('"'))
            if tokens[brace] == "{":
                j = brace + 1
                while j < pairs[brace]:
                    end = item_end(tokens, pairs, j, declarations=True)
                    item = tokens[j:end]
                    local = item_name(item)
                    if local:
                        imports[local] = item[item.index("link_name") + 2].strip('"') if "link_name" in item else local
                    j = end + 1
        if token != "#" or tokens[i + 1] != "[":
            continue
        end = pairs[i + 1]
        skip.update(range(i, end + 1))
        attr = tokens[i + 2:end]
        if attr[:1] == ["cfg"] and (condition(attr[2:-1], None) is False
                                     or attr[2:-1] == ["feature", "=", '"strip-spike"']):
            fixtures.update(range(i, item_end(tokens, pairs, end + 1, declarations=True) + 1))
        if not {"no_mangle", "export_name"}.intersection(attr):
            continue
        local = item_name(tokens[end + 1:item_end(tokens, pairs, end + 1, declarations=True)])
        if local == "$":
            # Local macro_rules templates take the exported identifier first.
            macro = next((j for j in range(i - 1, -1, -1) if tokens[j] == "macro_rules"), None)
            if macro is None:
                raise ValueError("unsupported export template outside macro_rules")
            macros.add(tokens[macro + 2])
        elif local:
            name = attr[attr.index("export_name") + 2].strip('"') if "export_name" in attr else local
            definitions[local].add(name)
            if i in fixtures:
                gated.add(name)
    if macros:
        for i, token in enumerate(tokens):
            if token in macros and tokens[i + 1] == "!":
                name = tokens[i + 3]
                definitions[name].add(name)
                skip.add(i + 3)
    return definitions, imports, skip, fixtures, gated


def item_name(item):
    for i, tok in enumerate(item):
        if tok in ("fn", "static"):
            return item[i + 1 + int(item[i + 1] == "mut")]


def export_inventory(ref, tree, cache):
    definitions, modules, gated = {}, {}, set()
    qualified = defaultdict(set)
    for path, text in sources(ref, cache):
        if not path.endswith(".rs"):
            continue
        tokens, _, pairs = lex(text)
        local, imports, skip, fixtures, host = rust_items(tokens, pairs)
        shipping = path in tree["files"]
        if shipping:
            gated.update(host)
            for spelling, names in local.items():
                definitions.update(dict.fromkeys(names, path))
                if names != {spelling}:
                    qualified[Path(path).stem, spelling].update(names)
        modules[path] = (tokens, local, imports, skip, fixtures, shipping)
    # Also follow simple re-exports such as pages.rs: pub(super) use page::write.
    for path, (tokens, _, _, skip, _, shipping) in modules.items():
        if shipping:
            for i in sorted(skip):
                if tokens[i] == "use" and tokens[i + 2:i + 3] == ["::"]:
                    module, item = tokens[i + 1], tokens[i + 3]
                    if (module, item) in qualified:
                        qualified[Path(path).stem, item].update(qualified[module, item])
    uses = {name: set() for name in definitions}
    for tokens, local, imports, skip, fixtures, shipping in modules.values():
        for i, token in enumerate(tokens):
            if i in skip or tokens[i - 1] in ("fn", "static", ".", "let", "as", "const", "mut"):
                continue
            if tokens[i + 1:i + 2] in ([":"], ["!"]):
                continue
            names = local.get(token)
            if tokens[i - 1] == "::" and i >= 2:
                names = qualified.get((tokens[i - 2], token), names)
            for name in names or (imports.get(token, token),):
                if name not in uses:
                    continue
                if not shipping or i in fixtures or name in gated:
                    uses[name].add("tests")
                else:
                    uses[name].add("extern" if token in imports else "rust")
    for name, kind in callers.native_uses(ref, definitions.keys(), cache):
        uses[name].add("tests" if name in gated else kind)
    return callers.inventory(definitions, uses), definitions


def clippy_counts(lines, *, operations=None, crates=()):
    # The sweep needs only the Clippy diagnostics. The gate also records zero
    # counts for libraries Cargo actually checked, including fresh artifacts.
    packages = {c.replace("-", "_"): c for c in crates}
    built = set()
    counts = Counter()
    finished = False
    for line in lines:
        event = json.loads(line)
        target = event.get("target", {})
        crate = packages.get(target.get("name"))
        if event["reason"] == "compiler-artifact" and crate and "custom-build" not in target["kind"]:
            built.add(crate)
        if event["reason"] == "compiler-message":
            message = event["message"]
            name = (message.get("code") or {}).get("code", "")
            if message["level"] == "error":
                raise ValueError("Clippy reported a compiler error")
            if name.startswith("clippy::"):
                counts[name] += 1
            elif operations is not None and name == "E0133":
                if not crate:
                    raise ValueError("unattributed unsafe operation")
                operations[crate] += 1
        elif event["reason"] == "build-finished":
            finished = event["success"]
    if not finished:
        raise ValueError("incomplete or failed Clippy run")
    if operations is not None:
        if not built or operations.keys() - built:
            raise ValueError("missing Clippy library results")
        for crate in built:
            operations.setdefault(crate, 0)
    return dict(sorted(counts.items()))


def diagnostics(production, lines):
    bare = Counter()
    production["clippy"] = clippy_counts(lines, operations=bare, crates=production["crates"])
    production["bare_ops"] = dict(sorted(bare.items()))


def locked_operations(ref):
    if git("ls-tree", ref, "--", str(LOCK)):
        return json.loads(git("show", f"{ref}:{LOCK}")).get("production", {}).get("bare_ops")


def operation_growth(old, new):
    # Old histories and the first lock recording the measurement have no
    # baseline. Once recorded, losing a report must not look like a fall.
    if "bare_ops" not in old:
        return
    counts = new.get("bare_ops", {})
    missing = (old["bare_ops"].keys() & new["crates"].keys()) - counts.keys()
    if missing:
        raise ValueError("missing Clippy results for " + ", ".join(sorted(missing)))
    for crate, count in counts.items():
        previous = old["bare_ops"].get(crate, 0)
        for _ in range(count - previous):
            yield dict(counter=f"bare_ops:{crate}", item=f"{previous} -> {count}", to=crate)


def totals(tree):
    total = Counter()
    for counts in tree["files"].values():
        total.update({k: v for k, v in counts.items() if k != "reason"})
        total["reasons"] += int("reason" in counts)
    total["largest_block"] = max((r.get("largest_block", 0) for r in tree["files"].values()), default=0)
    total["files"] = len(tree["files"])
    if "crates" in tree:
        total.setdefault("unsafe_shipping", 0)
        total.setdefault("unsafe_host", 0)
        total["edges"] = sum(map(len, tree["crates"].values()))
    if "clippy" in tree:
        total["clippy"] = sum(tree["clippy"].values())
    if "bare_ops" in tree:
        total["bare_ops"] = sum(tree["bare_ops"].values())
    return dict(sorted(total.items()))


def with_import_counts(production, inventory):
    # Imports are source sites but have no column in the version 2 lock.
    files = production["files"].copy()
    for path, row in files.items():
        count = sum(kind == "imports" for kind, _, _ in inventory[path].sites)
        if count:
            files[path] = dict(row, imports=count)
    return dict(production, files=files)


def violations(old, new, *, result=None, layers=None, renamed=None, step=False):
    # Without source evidence (count-only callers) no move is credited.
    before_total, after_total = totals(old), totals(new)
    moves = result["moves"] if result else []
    moved = {m["to"] for m in moves}
    credits = Counter((m["to"], m["counter"]) for m in moves)
    allowed = {a["counter"] for a in result["allowances"]} if result else set()
    named = result.get("replacement_cards", ()) if result else ()
    # A changed body pays only for a rise at its destination after exact
    # moves. It never enters the allowance set or credits a derived counter.
    for card in named:
        path, key = card["path"], card["counter"]
        before = old["files"].get((renamed or {}).get(path, path), {}).get(key, 0)
        credits[path, key] += card["amount"]
        if before + credits[path, key] > new["files"].get(path, {}).get(key, 0):
            yield f"{path}: unused replacement credit for {key}"
    reported = set()
    if named:
        for key in ("unsafe_lines", "unsafe_statements", "largest_block"):
            if after_total.get(key, 0) > before_total.get(key, 0):
                reported.add(key)
                yield f"replacement: total {key} {before_total.get(key, 0)} -> {after_total[key]}"
    for path, row in new["files"].items():
        before = old["files"].get((renamed or {}).get(path, path))
        if before is None and not (row.get("forbid") or row.get("reason")):
            yield f"{path}: new file needs #![forbid(unsafe_code)] or a safety reason"
        if before and before.get("forbid") and not row.get("forbid"):
            yield f"{path}: lost #![forbid(unsafe_code)]"
        if before and before.get("reason") and not (row.get("reason") or row.get("forbid")):
            yield f"{path}: lost safety reason"
        for key, value in row.items():
            # The split is enforced on matched sites, not as two independent
            # ceilings. Putting a firmware site behind a host guard is free.
            if key in ("reason", "forbid", "unsafe_shipping", "unsafe_host") or key in allowed:
                continue
            if "unsafe" in allowed and (key.startswith("unsafe_") or key == "largest_block"):
                continue
            # A split can take some counts from the total. Derived measures
            # such as unsafe lines have no individual sites to credit.
            split = before is None and key not in ("exports", "extern_c_fns", "fn_fields")
            if step or split or (path in moved and key not in budget.KINDS):
                if key not in reported and after_total[key] > before_total.get(key, 0):
                    reported.add(key)
                    yield f"{path}: total {key} {before_total.get(key, 0)} -> {after_total[key]}"
                continue
            limit = (before or {}).get(key, 0) + credits[path, key]
            if value > limit:
                yield f"{path}: {key} {limit} -> {value}"
    yield from budget.edge_errors(old["crates"], new["crates"], layers or budget.default_layers())
    if "clippy" not in old:
        return
    for lint, count in new.get("clippy", {}).items():
        limit = old["clippy"].get(lint, 0)
        if count > limit:
            yield f"{lint}: {limit} -> {count}"


def unreasoned(fixtures):
    return sorted(p for p, row in fixtures["files"].items()
                  if (row.get("unsafe") or row.get("exports")) and not row.get("reason"))


def fixture_violations(old, new, renamed=None):
    exceptions = set(old["grandfathered"])
    for path, row in new["fixtures"]["files"].items():
        original = (renamed or {}).get(path, path)
        before = old["fixtures"]["files"].get(original, {})
        if row.get("reason"):
            continue
        if before.get("reason"):
            yield f"{path}: host fixture lost its safety reason"
        elif row.get("unsafe") or row.get("exports"):
            if original not in exceptions or any(row.get(k, 0) > before.get(k, 0) for k in ("unsafe", "exports")):
                yield (f"{path}: add // SAFETY(unsafe_code): explaining the host-only fixture "
                       "and what it borrows")


def describe(tree):
    result = {"version": VERSION, "grandfathered": tree["grandfathered"],
              "grandfathered_count": len(tree["grandfathered"])}
    for scope in ("production", "fixtures"):
        result[scope] = dict(tree[scope], total=totals(tree[scope]))
    # Existing consumers read before.total and after.total as the unit budget.
    result["total"] = result["production"]["total"]
    return result


def report(old, new, errors, as_json, result):
    before, after = describe(old), describe(new)
    delta = Counter(after["fixtures"]["total"])
    delta.subtract(before["fixtures"]["total"])
    changes = {k: v for k, v in sorted(delta.items()) if v}
    if as_json:
        print(json.dumps({"before": before, "after": after, "fixture_changes": changes,
                          "errors": errors, **result}, sort_keys=True))
        return
    for label, tree in (("before", before), ("after", after)):
        for scope in ("production", "fixtures"):
            for path, row in sorted(tree[scope]["files"].items()):
                if label == "after" or row != new[scope]["files"].get(path):
                    print(label, scope, path, *(f"{k}={v}" for k, v in sorted(row.items())))
            print(label, scope, "total", *(f"{k}={v}" for k, v in tree[scope]["total"].items()
                                           if k not in ("unsafe_shipping", "unsafe_host")))
            if scope == "production":
                for key in ("unsafe_shipping", "unsafe_host"):
                    print(label, scope, key, tree[scope]["total"][key])
        if "export_callers" in tree["production"]:
            print(label, "export callers", tree["production"]["export_callers"]["counts"])
        for name, deps in sorted(tree["production"]["crates"].items()):
            print(label, name, "uses", *deps)
        for lint, value in tree["production"].get("clippy", {}).items():
            print(label, lint, value)
        print(label, "grandfathered fixtures", tree["grandfathered_count"])
    budget.display(result)
    print("fixture changes", *(f"{k}={v:+}" for k, v in changes.items()))
    for error in errors:
        print(error, file=sys.stderr)


def read_lock(path):
    lock = json.loads(path.read_text(encoding="utf-8"))
    if lock.get("version") != VERSION:
        raise ValueError(f"{path}: expected idiom lock version {VERSION}, found "
                         f"{lock.get('version', 'legacy unversioned lock')}. "
                         "Use the migrated lock or compare BASE HEAD without a lock.")
    return lock


def write_lock(path, tree):
    # Keep each sparse file record on one line. The two section headers
    # also carry any non-file budgets, such as Clippy for production.
    header = {k: tree[k] for k in ("version", "grandfathered")}
    parts = [json.dumps(header, indent=2)[:-2]]
    for scope in ("production", "fixtures"):
        parts.append(f',\n  "{scope}": {{\n')
        for name, values in sorted(tree[scope].items()):
            if name != "files":
                text = json.dumps(values, indent=2, sort_keys=True).replace("\n", "\n    ")
                parts.append(f'    "{name}": {text},\n')
        parts.append('    "files": {\n')
        parts.append(",\n".join(f"      {json.dumps(k)}: {json.dumps(v, sort_keys=True)}"
                                 for k, v in sorted(tree[scope]["files"].items())))
        parts.append("\n    }\n  }")
    path.write_text("".join(parts) + "\n}\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for action in ("check", "update", "compare", "step"):
        cmd = commands.add_parser(action)
        cmd.add_argument("--json", action="store_true")
        if action == "step":
            cmd.add_argument("--details", action="store_true", help="also list site moves and credits")
        cmd.add_argument("--clippy", type=Path, help="Cargo JSON lines for this tree")
        if action in ("compare", "step"):
            cmd.add_argument("base")
            cmd.add_argument("head", nargs="?" if action == "step" else None, default="HEAD")
            cmd.add_argument("--base-clippy", type=Path)
        else:
            cmd.add_argument("--lock", type=Path, default=LOCK)
    operations = commands.add_parser(
        "operations", help="Report syntactic unsafe operations without checking budgets",
        description="JSON by crate, file and site. Operations include nested blocks. Direct counts and "
                    "totals count each occurrence once. Host includes fixtures and cfg-excluded items. "
                    "Names and simple types are heuristic. No macro expansion or analysis through wrappers.")
    operations.add_argument("revision", nargs="?", help="Git revision (default: worktree)")
    args = parser.parse_args()
    if args.action == "operations":
        print(json.dumps(operation_report(args.revision), sort_keys=True, indent=2))
        return 0
    if args.action in ("compare", "step") and bool(args.clippy) != bool(args.base_clippy):
        parser.error("compare needs both Clippy reports or neither")
    if args.action == "step":
        return step(args)
    base, tip = (args.base, args.head) if args.action == "compare" else ("HEAD", None)
    old, new, result, errors = evaluate(args, base, tip, {}, {})
    report(old, new, errors, args.json, result)
    return int(bool(errors))


def segments(base, tip):
    start, end = budget.revision(base), budget.revision(tip)
    history = budget.git("log", "--first-parent", "--reverse", "--format=%H%x09%P%x09%s",
                         f"{start}..{end}").splitlines()
    if start == end:
        yield start, end, budget.git("show", "-s", "--format=%s", end).strip()
        return
    previous = start
    for row in history:
        commit, parents, subject = row.split("\t", 2)
        if not parents or parents.split()[0] != previous:
            break
        previous = commit
        if " " in parents or commit == end:
            yield start, commit, subject
            start = commit
    if start != end:
        raise ValueError(f"{base} is not a first-parent ancestor of {tip}")


def step(args):
    cache, measured, reports = {}, {}, []
    parts = list(segments(args.base, args.head))
    for base, tip, subject in parts:
        try:
            old, new, result, errors = evaluate(args, base, tip, cache, measured)
            for label, tree in (("before", old), ("after", new)):
                result[label] = dict(total=totals(tree["production"]))
        except (ValueError, KeyError, SyntaxError, configparser.Error) as error:
            result, errors = {}, [str(error)]
        reports.append(dict(result, base=base, tip=tip, subject=subject, errors=errors))
        if not args.json:
            if args.details and result:
                budget.display(result)
                for key in ("unsafe_shipping", "unsafe_host"):
                    print("production", key, result["before"]["total"][key], result["after"]["total"][key])
            print(base[:9], tip[:9], subject, "FAIL" if errors else "PASS")
            for error in errors:
                print(f"{base[:9]}..{tip[:9]} {error}", file=sys.stderr)
    if args.json:
        print(json.dumps(reports[0] if len(reports) == 1 else {"segments": reports}, sort_keys=True))
    return int(any(r["errors"] for r in reports))


def evaluate(args, base, tip, cache, measured):
    before, after = {}, {}
    comparing = tip is not None
    if comparing:
        old = snapshot(base, cache, measured, before)
        new = snapshot(tip, cache, measured, after)
        # Compare is source-only. Derive the historical exceptions from BASE
        # even if it has no lock or predates the two scopes.
        old["grandfathered"] = unreasoned(old["fixtures"])
        for tree, ref, path, endpoint in ((old, base, args.base_clippy, args.base),
                                          (new, tip, args.clippy, args.head)):
            if path and budget.revision(ref) == budget.revision(endpoint):
                diagnostics(tree["production"], path.read_bytes().splitlines())
            elif args.action == "step" and (counts := locked_operations(ref)) is not None:
                tree["production"]["bare_ops"] = counts
    else:
        old = read_lock(args.lock) if args.lock.exists() or args.action == "check" else None
        if old and not args.clippy and args.action == "check":
            del old["production"]["clippy"]
        # A count lock cannot prove identity and can itself have been edited.
        tracked = snapshot(base, cache, measured, before)
        new = snapshot(None, cache, measured, after)
    if not comparing and args.clippy:
        diagnostics(new["production"], args.clippy.read_bytes().splitlines())
    elif args.action == "update":
        output = subprocess.check_output(CLIPPY, cwd="rust", env=dict(os.environ, RUSTC_BOOTSTRAP="1"))
        diagnostics(new["production"], output.splitlines())
    if old is None:
        old = dict(new, grandfathered=[])
    renamed = budget.renames(before, after)
    fixture_base = old
    baseline = old["production"]
    if not comparing:
        baseline = tracked["production"]
        # The worktree lock may already reflect the move. Only the committed
        # lock can grant a previous path exception or a Clippy budget.
        if args.lock == LOCK and git("ls-tree", "HEAD", "--", str(LOCK)):
            fixture_base = json.loads(git("show", f"HEAD:{LOCK}"))
        if "clippy" in old["production"]:
            baseline["clippy"] = fixture_base["production"]["clippy"]
        if "bare_ops" in fixture_base["production"]:
            baseline["bare_ops"] = fixture_base["production"]["bare_ops"]
            if not args.clippy and args.action == "check":
                # Fast source checks retain the committed count without remeasuring.
                new["production"]["bare_ops"] = baseline["bare_ops"]
    growth = list(operation_growth(baseline, new["production"]))
    if args.action != "compare":
        # A lock records the inventory but grants no source credit.
        if base not in cache:
            cache[base] = export_inventory(base, baseline, cache)
        previous, _ = cache[base]
        if tip not in cache:
            cache[tip] = export_inventory(tip, new["production"], cache)
        current, paths = cache[tip]
        new["production"]["export_callers"] = current
        growth.extend(callers.growth(previous, current, paths))
    delta = Counter(totals(new["production"]))
    delta.subtract(totals(baseline))
    result, errors, layers = budget.evaluate(before, after, base, tip, action=args.action, extra=growth,
                                             production_delta=delta)
    new["grandfathered"] = [p for p in unreasoned(new["fixtures"])
                             if renamed.get(p, p) in fixture_base["grandfathered"]]
    errors.extend(violations(with_import_counts(baseline, before), with_import_counts(new["production"], after),
                             result=result, layers=layers,
                             renamed=renamed, step=args.action == "step"))
    errors.extend(fixture_violations(fixture_base, new, renamed))
    if args.action == "check" and not errors and old != new:
        errors.append("counts changed, run idiom_ratchet.py update and commit the lock")
    if args.action == "update" and not errors:
        write_lock(args.lock, new)
    return old, new, result, errors


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, SyntaxError, configparser.Error,
            subprocess.CalledProcessError) as error:
        sys.exit(f"idiom ratchet: {error}")
