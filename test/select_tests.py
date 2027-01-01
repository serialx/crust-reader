#!/usr/bin/env python3
"""Find default-lane host tests through file readers and the history map."""
import argparse
import ast
from bisect import bisect_left
from collections import defaultdict, deque
import csv
from dataclasses import dataclass
from fnmatch import fnmatch
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys


EXCLUDED = "mutation|historical|exhaustive"
PROGRAMS = {".py", ".sh", ".js", ".cjs", ".mjs", ".c", ".cc", ".cpp", ".h",
            ".hpp", ".inc", ".rs", ".go", ".in", ".S"}
COMMON = {"mod.rs", "lib.rs", "main.cpp", "__init__.py", "README.md", "CMakeLists.txt"}


def git(*args):
    return subprocess.check_output(["git", *args]).decode(errors="surrogateescape")


def changes(base, head, paths_from):
    revisions = [git("rev-parse", "--verify", "--end-of-options", rev + "^{commit}").strip()
                 for rev in (base, head)]
    if subprocess.call(["git", "merge-base", "--is-ancestor", *revisions]):
        raise ValueError("BASE must be an ancestor of HEAD")
    # With -z each rename has two separate path fields.
    fields = iter(git("diff", "--name-status", "-z", "-M", *revisions).split("\0")[:-1])
    paths = set()
    for status in fields:
        paths.add(next(fields))
        if status.startswith(("R", "C")):
            paths.add(next(fields))
    if paths_from:
        paths.intersection_update(paths_from.read_text().splitlines())
    # A registration edit changes that test, not every test in the same file.
    lines = defaultdict(set)
    for path in sorted(paths):
        if is_cmake(Path(path)):
            diff = git("diff", "-U0", *revisions, "--", path)
            for start, count in re.findall(r"^@@ .*?\+(\d+),?(\d*) @@", diff, re.M):
                lines[path].update(range(int(start), int(start) + int(count or 1)))
    return paths, lines


def is_cmake(path):
    return path.name == "CMakeLists.txt" or path.suffix == ".cmake"


@dataclass
class Test:
    name: str
    command: list[str]
    environment: list[str]
    location: str
    disabled: bool = False
    build_targets: tuple[str, ...] = ()


def configured(build):
    raw = subprocess.check_output(["ctest", "--test-dir", build, "--show-only=json-v1",
                                   "-LE", EXCLUDED])
    data = json.loads(raw)
    graph = data["backtraceGraph"]
    # CTest drops the entire command when the executable has not been built.
    missing = {}
    for path in build.rglob("CTestTestfile.cmake"):
        for line in path.read_text().splitlines():
            if line.startswith("add_test("):
                name, *command = shlex.split(line[9:-1])
                missing[name] = command
    for item in data["tests"]:
        name = item["name"]
        props = {p["name"]: p["value"] for p in item["properties"]}
        command = item.get("command") or missing.get(name, [])
        if "backtrace" in item:
            node = graph["nodes"][item["backtrace"]]
            file = os.path.relpath(graph["files"][node["file"]])
            location = f"{file}:{node['line']}"
        else:
            # Catch2 registers a placeholder until its executable is built.
            directory = Path(props["WORKING_DIRECTORY"])
            if name.endswith("_NOT_BUILT"):
                command = [str(directory / name.removesuffix("_NOT_BUILT"))]
            location = f"{os.path.relpath(directory)}/CTestTestfile.cmake:1"
        # Products that the command opens indirectly, e.g. one executable per panel.
        declared = tuple(label.removeprefix("build:") for label in props.get("LABELS", [])
                         if label.startswith("build:"))
        yield Test(name, command, props.get("ENVIRONMENT", []), location, props.get("DISABLED", False), declared)


def statements(text):
    """Read literal CMake calls, including multiline lists of sources."""
    # Each entry marks the true arm of an exact if(APPLE). Nested conditions
    # do not cancel an enclosing Mac restriction.
    apple = []
    for match in re.finditer(r"(?im)^[ \t]*(\w+)\s*\((.*?)\)", text, re.S):
        args = re.sub(r"(?m)#.*", "", match[2]).split()
        kind = match[1].lower()
        if kind == "if":
            apple.append(args == ["APPLE"])
        elif kind in {"else", "elseif"} and apple:
            apple[-1] = False
        elif kind == "endif" and apple:
            apple.pop()
        elif args:
            line = text.count("\n", 0, match.start()) + 1
            yield kind, [arg.strip('"') for arg in args], line, match[0], any(apple)


def excluded_by_label(kind, args):
    """Read literal lane assignments for tests absent from this host's CTest list."""
    if kind == "set_tests_properties":
        prop = args.index("PROPERTIES")
        for key, value in zip(args[prop + 1::2], args[prop + 2::2]):
            if key == "LABELS" and re.search(EXCLUDED, value):
                yield from args[:prop]
    elif kind == "set_property" and args[0] == "TEST" and "PROPERTY" in args:
        prop = args.index("PROPERTY")
        if args[prop + 1:prop + 2] == ["LABELS"] and re.search(EXCLUDED, " ".join(args[prop + 2:])):
            yield from (name for name in args[1:prop] if name not in {"APPEND", "APPEND_STRING"})
    elif kind == "xp_test_lanes":
        # test/cmake/test_lanes.cmake lists excluded suites before BINARIES.
        for arg in args:
            if arg == "BINARIES":
                break
            if arg not in {"MUTATION", "HISTORICAL", "EXHAUSTIVE"}:
                yield arg


class Readers:
    def __init__(self, paths):
        # Each edge records where a program, target or test names its input.
        self.edges = defaultdict(dict)
        self.mac_only = set()
        self.changed = paths
        self.tracked = git("ls-files", "-z").split("\0")[:-1]
        self.files = set(self.tracked) | paths
        self.modules = {"/".join(p.split("/")[-2:]) for p in self.files if p.endswith(".py")}
        self.names = defaultdict(list)
        self.folders = defaultdict(list)
        self.non_docs = defaultdict(list)
        for path in sorted(self.files):
            self.names[Path(path).name].append(path)
            folder = str(Path(path).parent)
            if path in paths and folder != "." and path != "scripts/idiom.lock":
                self.folders[folder].append(path)
                if not path.endswith(".md"):
                    self.non_docs[folder].append(path)

    def resolve(self, token, directory):
        if token.startswith("/") and token.startswith(str(Path.cwd()) + "/"):
            token = os.path.relpath(token)
        token = token.removeprefix("./").rstrip("/")
        if token in self.files:
            yield token
            return
        local = os.path.normpath(f"{directory}/{token}")
        if local in self.files:
            yield local
            return
        name = token.rsplit("/", 1)[-1]
        matches = self.names.get(name, [])
        if len(matches) == 1 and name not in COMMON:
            yield matches[0]
        elif "/" in token:
            yield from (path for path in matches if path.endswith("/" + token))

    def imports(self, text, file):
        try:
            tree = ast.parse(text, filename=file)
        except SyntaxError:
            return  # A template or code for another Python version can still name files.
        for node in ast.walk(tree):
            if not isinstance(node, (ast.Import, ast.ImportFrom)):
                continue
            prefix = node.module if isinstance(node, ast.ImportFrom) else None
            modules = [alias.name for alias in node.names]
            if prefix:
                modules = [prefix, *(prefix + "." + name for name in modules
                                     if (prefix.split(".")[-1] + "/" + name + ".py")
                                     in self.modules)]
            for module in modules:
                token = module.replace(".", "/") + ".py"
                for ref in self.resolve(token, os.path.dirname(file)):
                    self.edges[ref].setdefault(file, f"{file}:{node.lineno}")

    def scan(self, text, reader, file, start=1):
        directory = os.path.dirname(file)
        # Programs often name a directory only to set an import path.
        folders = self.non_docs if reader == file and ".md" not in text else self.folders
        if file.endswith(".py"):
            self.imports(text, file)
        for number, line in enumerate(text.splitlines(), start):
            # Recognize "src" / "subdir" / "file" and CMake source paths.
            line = re.sub(r"""['"]\s*/\s*['"]""", "/", line)
            line = line.replace("${CMAKE_CURRENT_SOURCE_DIR}/", directory + "/")
            line = line.replace("${REPO_ROOT}/", "")
            refs = set()
            for token in re.findall(r"[\w./+-]+", line):
                if "." in token or token in self.files or token in self.names:
                    refs.update(self.resolve(token, directory))
                # A directory named on its own counts. A sibling's path does not.
                # The word "test" is also a verb, a CMake keyword and a Cargo command.
                folder = token.rstrip("/")
                if folder == "test":
                    glob = re.search(r"""['"]test['"]\s*\)\.r?glob\(['"]([^'"]+)""", line)
                    if glob:
                        refs.update(p for p in folders.get(folder, ()) if Path(p).match(glob[1]))
                elif "/" in folder or f'"{folder}"' in line or f"'{folder}'" in line:
                    refs.update(folders.get(folder, ()))
                if token.split("/")[-1] in {"idiom_ratchet", "idiom_ratchet.py"}:
                    refs.add("scripts/idiom.lock")
            if file.endswith(".rs"):
                for module in re.findall(r"\bmod\s+(\w+);", line):
                    refs.update(self.resolve(module + ".rs", directory))
            for ref in refs:
                if ref == reader:
                    continue
                if line.lstrip().startswith(("# ", "//")):
                    if ref not in self.changed or (reader == file and ref.endswith(".md")):
                        continue  # A comment neither imports a reader nor reads a document.
                self.edges[ref].setdefault(reader, f"{file}:{number}")

    def sources(self, changed_lines):
        fallback = {}
        excluded = set()
        mac_excluded = set()
        for file in sorted(self.files):
            path = Path(file)
            if not file.startswith("test/") or not path.is_file() or path.is_symlink():
                continue
            if path.suffix in PROGRAMS:
                self.scan(path.read_text(errors="replace"), file, file)
            elif is_cmake(path):
                text = path.read_text()
                for kind, args, line, call, apple in statements(text):
                    site = f"{file}:{line}"
                    mac_excluded.update(excluded_by_label(kind, args))
                    if kind == "add_test":
                        name = args[1] if args[0] == "NAME" else args[0]
                        if apple and args[0] == "NAME" and "$" not in name:
                            self.mac_only.add(name)
                        fallback[name] = Test(name, args[3:] if args[0] == "NAME" else args[1:], [], site)
                    elif kind == "set_tests_properties":
                        names = args[:args.index("PROPERTIES")]
                        if "LABELS" in args and re.search(EXCLUDED, call):
                            excluded.update(names)
                        for name in names:
                            self.edges[site]["registration:" + name] = site
                    elif kind in {"add_executable", "add_library", "target_sources",
                                  "target_link_libraries", "set", "add_custom_command"}:
                        site = "target:" + (args[1] if args[0] == "OUTPUT" else args[0])
                    else:
                        continue
                    self.scan(call, site, file, line)
                    if any(n in changed_lines.get(file, ()) for n in range(line, line + call.count("\n") + 1)):
                        self.edges[file][site] = f"{file}:{line}"
                    for arg in args[1:]:
                        self.edges["target:" + arg][site] = f"{file}:{line}"
                        for var in re.findall(r"\$\{(\w+)\}|TARGET_FILE:(\w+)", arg):
                            self.edges["target:" + "".join(var)][site] = f"{file}:{line}"
        self.mac_only.difference_update(mac_excluded)
        return [test for name, test in fallback.items() if name not in excluded]

    def register(self, test):
        key = "test:" + test.name
        # These are readers even when a more specific history prefix wins.
        if test.name == "home_app_owners":
            # The host crate includes app/mod.rs with its test submodules.
            for path in self.changed:
                if path.startswith("rust/crates/xp-ffi/src/app/"):
                    self.edges[path][key] = "test/home_ui/app_owner/lib.rs:26"
        if test.name in {"files_border", "settings_border"}:
            for table in ("scope.tsv", "kernels.tsv"):
                manifest = Path("test") / test.name / table
                with manifest.open() as stream:
                    for line, row in enumerate(csv.DictReader(stream, delimiter="\t"), 2):
                        self.edges[row["path"]][key] = f"{manifest}:{line}"
        self.edges[test.location][key] = test.location
        self.edges["registration:" + test.name][key] = test.location
        file, line = test.location.rsplit(":", 1)
        command = test.command
        self.scan(" ".join(command + test.environment), key, file, int(line))
        for arg in command:
            self.edges["target:" + Path(arg).name][key] = test.location
        if "-m" in command and command.index("-m") + 1 < len(command):
            module = command[command.index("-m") + 1].replace(".", "/") + ".py"
            for path in self.resolve(module, os.path.dirname(file)):
                self.edges[path][key] = test.location
        if "discover" in command and "-s" in command:
            directory = os.path.relpath(command[command.index("-s") + 1])
            pattern = command[command.index("-p") + 1] if "-p" in command else "test*.py"
            for path in self.files:
                # unittest recurses into packages only.
                parent = Path(path).parent
                if (path.startswith(directory + "/") and fnmatch(Path(path).name, pattern)
                        and (str(parent) == directory or str(parent / "__init__.py") in self.files)):
                    self.edges[path][key] = test.location

    def find(self, path):
        queue = deque([(path, "")])
        seen = {path}
        while queue:
            node, first = queue.popleft()
            for reader, site in self.edges[node].items():
                if reader in seen:
                    continue
                seen.add(reader)
                if reader.startswith("test:"):
                    yield reader[5:], first or site
                else:
                    queue.append((reader, first or site))


MAP = Path("test/select_map.tsv")


@dataclass
class Tie:
    line: int
    target: str
    reason: str
    tests: set[str]


def history_map(readers, known, configured_tree, *, mac_host=sys.platform == "darwin"):
    """Validate even rows outside this diff so a removed test fails the lane."""
    tracked = sorted(readers.tracked)
    groups = {}
    ties = defaultdict(list)
    unresolved = set()
    skipped = set()
    for number, raw in enumerate(MAP.read_text().splitlines(), 1):
        if not raw or raw.startswith("#"):
            continue
        site = f"{MAP}:{number}"
        fields = raw.split("\t")
        if len(fields) != 3 or any(not field or field != field.strip() for field in fields):
            raise ValueError(f"{site}: expected prefix, test and reason separated by tabs")
        prefix, target, reason = fields
        index = bisect_left(tracked, prefix)
        if index == len(tracked) or not tracked[index].startswith(prefix):
            raise ValueError(f"{site}: no tracked path starts with {prefix!r}")
        if target.startswith("folder:"):
            folder = target.removeprefix("folder:")
            if not folder.startswith("test/") or any(
                    part in {"", ".", ".."} for part in folder.split("/")):
                raise ValueError(f"{site}: expected folder:test/DIR")
            if folder not in groups:
                # Use the same transitive readers as a file change, including
                # tests registered outside the folder that import its helpers.
                groups[folder] = {name for path in tracked if path.startswith(folder + "/")
                                  for name, _ in readers.find(path)}
            names = groups[folder]
        else:
            names = {target} if target in known else set()
        if not names:
            if not configured_tree:
                unresolved.add(target)
            elif not mac_host and not target.startswith("folder:") and target in readers.mac_only:
                # Keep the empty tie so a broader prefix cannot select other tests.
                skipped.add(target)
            else:
                raise ValueError(f"{site}: no default-lane test for {target!r}")
        ties[prefix].append(Tie(number, target, reason, names))
    if skipped:
        print(f"Mac-only map targets skipped: {len(skipped)}", file=sys.stderr)
    if unresolved:
        print(f"CMake text cannot resolve {len(unresolved)} map targets. "
              "Use --build for a full check.", file=sys.stderr)
    return ties


def select(readers, paths, ties, why):
    selected = defaultdict(list)
    unseen = []
    for path in sorted(paths):
        found = list(readers.find(path))
        for name, site in found:
            label = "reader " if why else ""
            selected[name].append(f"{label}{path} at {site}")
        prefix = max((p for p in ties if path.startswith(p)), key=len, default=None)
        mapped = False
        if prefix:
            for tie in ties[prefix]:
                cause = f"{path} at {MAP}:{tie.line}"
                if why:
                    cause = f"map {cause} ({prefix} -> {tie.target}, {tie.reason})"
                for name in tie.tests:
                    selected[name].append(cause)
                    mapped = True
        if not found and not mapped:
            unseen.append(path)
    return selected, unseen


def targets(tests, build):
    outputs = set()
    declared = set()
    root = build.resolve()
    for test in tests:
        declared.update(test.build_targets)
        for arg in test.command + test.environment:
            for value in re.split("[=:;]", arg):
                if value.startswith("/"):
                    path = Path(os.path.normpath(value))
                    if path.is_relative_to(root) and path != root:
                        outputs.add(str(path.relative_to(root)))
    if (outputs or declared) and (root / "build.ninja").is_file():
        # Some commands also name scratch directories that the tests create.
        listing = subprocess.check_output(["ninja", "-C", root, "-t", "targets", "all"], text=True)
        known = {line.rsplit(": ", 1)[0] for line in listing.splitlines()}
        if missing := declared - known:
            raise ValueError("Unknown declared Ninja target: " + ", ".join(sorted(missing)))
        for path in sorted(outputs - known):
            print(f"not a Ninja target: {path}", file=sys.stderr)
        outputs.intersection_update(known)
    return sorted(outputs | declared)


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog=(
        "The search misses tests that walk rust/ or src/ without naming a file, and tests "
        "that link the Rust archive without naming a source. Declare indirect prerequisites "
        "with CTest labels build:TARGET next to add_test. If a test fails for a "
        "missing output, add that target and rerun it. With Ninja, paths that are not "
        "build outputs are reported on stderr. Run from the repository root."))
    parser.add_argument("base", metavar="BASE")
    parser.add_argument("head", metavar="HEAD")
    parser.add_argument("--build", type=Path, help="configured CTest tree (otherwise scan CMake text)")
    parser.add_argument("--also", nargs="+", default=[], metavar="NAME")
    parser.add_argument("--failed", type=Path, help="one previously failed test name per line")
    parser.add_argument("--paths-from", type=Path, help="limit the diff to paths listed one per line")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--why", action="store_true", help="show reader and map causes with line numbers")
    mode.add_argument("--targets", action="store_true", help="print Ninja targets relative to BUILD")
    mode.add_argument("--ctest", action="store_true", help="print a command for the selected tests")
    args = parser.parse_args()
    try:
        paths, lines = changes(args.base, args.head, args.paths_from)
        readers = Readers(paths)
        tests = readers.sources(lines)
        if args.build:
            tests = list(configured(args.build))
        elif args.targets:
            parser.error("--targets requires --build")
        else:
            print("No --build: using CMake text only. Generated names may be missing.", file=sys.stderr)
        known = {test.name: test for test in tests}
        for test in tests:
            readers.register(test)
        ties = history_map(readers, known, args.build is not None)
        selected, unseen = select(readers, paths, ties, args.why)
        for name in args.also:
            selected[name].append("task card")
        if args.failed:
            for number, name in enumerate(args.failed.read_text().splitlines(), 1):
                if name.strip():
                    selected[name.strip()].append(f"failed at {args.failed}:{number}")
        names = sorted(selected)
        if unknown := selected.keys() - known.keys():
            parser.error("unknown default-lane test: " + ", ".join(sorted(unknown)))
        for name in names:
            if known[name].disabled:
                print(f"Disabled at configure time: {name}", file=sys.stderr)
        if args.targets:
            for output in targets([known[name] for name in names], args.build):
                print(output)
        elif args.ctest:
            regex = "^(" + "|".join(map(re.escape, names)) + ")$" if names else "^$"
            print(shlex.join(["ctest", "--test-dir", str(args.build or "build/test"),
                              "--output-on-failure", "-R", regex]))
        else:
            for name in names:
                print(f"{name}: " + ", ".join(selected[name]))
            for path in unseen:
                print("no reader:", path)
    except (OSError, subprocess.CalledProcessError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
