"""Source evidence for export allowance cards. Never execute a compared tree."""
import ast
import io
from pathlib import Path
import re
import subprocess


KINDS = ("native", "rust", "extern", "tests", "none")
SUFFIXES = (".cpp", ".cc", ".c", ".h", ".hpp", ".inl", ".inc", ".cxx", ".tpp",
            ".cpp.txt", ".cpp.in", ".h.in", ".inc.txt", ".h.txt", ".c.in", ".hpp.in", ".in", ".py")


def git(folder, *args, data=None):
    return subprocess.check_output(["git", "-C", folder, *args], input=data)


def native_sources(ref, cache):
    """Read the SDK pin in the revision, or the checked-out SDK for the worktree."""
    roots = ["src", "lib", "test", "rust/test", "rust/crates", "freeink-sdk"]
    if ref:
        files = tree(".", ref, roots, cache)
    else:
        names = git(".", "ls-files", "-co", "--exclude-standard", "-z", "--", *roots)
        files = ((p, None) for p in set(names.decode().split("\0")) if p)
    for path, text in files:
        if path == "freeink-sdk":
            if ref:
                for name, src in tree(path, text, ["libs"], cache):
                    if src is not None:
                        yield "native", name, src
            else:
                for name in git(path, "ls-files", "-co", "--exclude-standard", "-z", "--", "libs").decode().split("\0"):
                    source = Path(path, name)
                    if name.endswith(SUFFIXES) and source.is_file():
                        yield "native", name, source.read_text(errors="replace")
            continue
        if not path.endswith(SUFFIXES):
            continue
        if path.startswith("rust/crates/") and not any(part in path for part in ("/tests/", "/crust-sim/", "/include/")):
            continue
        if not ref:
            if not Path(path).is_file():
                continue
            text = Path(path).read_text(errors="replace")
        yield "native" if path.startswith(("src/", "lib/")) else "tests", path, text


def tree(folder, ref, roots, cache):
    names = {}
    for row in git(folder, "ls-tree", "-rz", ref, "--", *roots).split(b"\0")[:-1]:
        head, path = row.split(b"\t", 1)
        _, kind, oid = head.split()
        name = path.decode()
        if name == "freeink-sdk" and kind == b"commit":
            yield name, oid.decode()
        elif kind == b"blob" and name.endswith(SUFFIXES):
            names[name] = oid
    missing = set(names.values()) - cache.keys()
    blobs = io.BytesIO(git(folder, "cat-file", "--batch", data=b"".join(h + b"\n" for h in missing)))
    for _ in missing:
        oid, _, length = blobs.readline().split()
        cache[oid] = blobs.read(int(length)).decode(errors="replace")
        blobs.read(1)
    for name, oid in names.items():
        yield name, cache[oid]


# Test-only preprocessor arms in shipping files. Unknown board guards remain possible.
HOST = re.compile(r"#(?:ifndef\s+ARDUINO|ifdef\s+(?:XP_APP_TEST|BLETURNER_TESTING|BLE_PAGE_TURNER_PROBE)"
                  r"|if\s+defined\(XP_APP_TEST\)(?:\s*\|\|\s*defined\(XP_CLIPPING_TEST\))?"
                  r"|if\s+!defined\(ARDUINO\)"
                  r"|if\s+defined\(XP_STRIP_RENDER\)\s*&&\s*XP_STRIP_RENDER)\s*$")
TOKEN = re.compile(r"""//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\w+|::|->|[^\s]""", re.S)


def references(text, names, kind):
    """Count direct calls and address uses. Drop typed prototypes and definitions."""
    guards, tokens, pairs, stack = [], [], {}, []
    def without_comments(match):
        value = match[0]
        return "\n" * value.count("\n") + " " if value.startswith(("//", "/*")) else value

    for line in TOKEN.sub(without_comments, text).splitlines():
        line = line.strip()
        if line.startswith(("#if", "#else", "#elif", "#endif")):
            if line.startswith("#if"):
                guards.append(bool(HOST.fullmatch(line)))
            elif guards and line.startswith("#endif"):
                guards.pop()
            elif guards:
                guards[-1] = False
            continue
        if line.startswith(("#include", "#pragma")):
            continue
        for match in TOKEN.finditer(line):
            word = match[0]
            if word == "(":
                stack.append(len(tokens))
            elif word == ")" and stack:
                pairs[stack.pop()] = len(tokens)
            tokens.append((word, "tests" if any(guards) else kind))
    words = [word for word, _ in tokens] + ["", "", ""]
    for i, (name, scope) in enumerate(tokens):
        if name not in names:
            continue
        prev, following = words[i - 1], words[i + 1]
        if prev in ("#", "define", "ifdef", "ifndef") or following == "=":
            continue
        if i + 1 in pairs:
            end = pairs[i + 1] + 1
            if words[end] in ("noexcept", "const"):
                end += 1
            typed = (prev.isidentifier() and prev not in ("return", "co_return", "else", "throw", "do")
                     or prev in ("*", "&", ">") and words[i - 2].isidentifier())
            if typed and words[end] in (";", "{", "="):
                continue
        elif following == "[" and prev == "const":
            continue
        yield name, scope


def native_uses(ref, names, cache):
    # Filter whole files before tokenizing. Fixtures also build snippets from Python literals.
    for kind, path, text in native_sources(ref, cache):
        if names.isdisjoint(re.findall(r"\w+", text)):
            continue
        if path.endswith(".py"):
            if kind == "tests":
                for node in ast.walk(ast.parse(text)):
                    if isinstance(node, ast.Constant) and isinstance(node.value, str):
                        if ";" in node.value or "assert(" in node.value:
                            yield from references(node.value, names, kind)
        else:
            yield from references(text, names, kind)


def inventory(definitions, uses):
    groups = {kind: [] for kind in KINDS}
    for name in sorted(definitions):
        kind = next((k for k in KINDS if k in uses[name]), "none")
        groups[kind].append(name)
    return dict(counts={k: len(v) for k, v in groups.items()},
                names={k: v for k, v in groups.items() if k != "native"})


def growth(before, after, definitions):
    for kind, names in after["names"].items():
        for name in sorted(set(names) - set(before["names"][kind])):
            yield dict(counter=f"export_{kind}", item=name, to=definitions[name])
