#!/usr/bin/env python3
"""Store firmware images, reports and screen captures by content. See gate.md."""
import argparse
import ast
from concurrent.futures import ThreadPoolExecutor
import contextlib
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import random
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
UI = ROOT / "test/ui_screens"
SCHEMA = 1
ENTRY = re.compile(r"(images|captures)/([0-9a-f]{2})/\2[0-9a-f]{62}")
ARTIFACTS = ("firmware.bin", "firmware.elf", "partitions.bin", "bootloader.bin")

# A group that opens one of these screens starts the radio, and its heap
# readings vary between runs of one image.
RADIO = {"WifiSelection", "NetworkModeSelection", "CrossPointWebServer"}
# Other network families are refused unless repeated runs did not vary. Step 38
# repeated each case of the groups below at least three times on two images
# with equal panel bytes, pixels, refreshes, heap marks and card files.
NETWORK = ("wifi", "fixture-wifi", "transfer", "calibre", "hotspot", "ota", "font-download",
           "plugins", "plugin-", "opds", "koreader", "reader-sync", "clock", "fixture-opds",
           "fixture-ko", "fixture-plugin", "fixture-hub", "fixture-upd-ota", "fixture-upd-font")
REPEATABLE = ("koreader", "opds", "plugin-readme")
REPEATABLE_FIXTURES = ("fixture-opds-", "fixture-koauth-", "fixture-kosync-", "fixture-plugin-",
                       "fixture-hub-", "fixture-upd-ota-", "fixture-upd-font-")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def content_digest(path):
    """Hash a file. For a sparse card image read only the data, by position."""
    if path.stat().st_size < 1 << 28:
        return digest(path)
    size, block, position = path.stat().st_size, 1 << 16, 0
    result = hashlib.sha256(f"sparse {size}\n".encode())
    with path.open("rb", buffering=0) as stream:
        while position < size:
            try:
                start = os.lseek(stream.fileno(), position, os.SEEK_DATA)
            except OSError:  # Only a hole remains.
                break
            # The file system chooses the extents. Hash fixed nonzero blocks,
            # so that a copy with other holes has the same digest.
            position = max(position, start - start % block)
            stream.seek(position)
            data = stream.read(block)
            if data.count(0) != len(data):
                result.update(position.to_bytes(8, "big") + data)
            position += block
    return result.hexdigest()


def key_digest(key):
    return hashlib.sha256(json.dumps(key, sort_keys=True).encode()).hexdigest()


def inventory(root):
    files = {}
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"Refusing to store a link: {path}")
        if path.is_file():
            files[path.relative_to(root).as_posix()] = content_digest(path)
    return files


def clone(source, dest):
    # Preserve sparse card images. An ordinary copy can expand to TB.
    subprocess.run(["cp", "-cR" if sys.platform == "darwin" else "-a", str(source), str(dest)],
                   check=True, stderr=subprocess.PIPE, text=True)


class Store:
    """Immutable entries, each one directory that appears by a single rename.

    A reader copies an entry first and then checks each file of its copy. A
    missing, partial or changed entry is a miss, so entries can be deleted at
    any time, also while other workers use them.
    """

    def __init__(self, root):
        self.root = Path(root).resolve()

    def path(self, kind, key):
        name = key_digest(key)
        return self.root / kind / name[:2] / name

    @contextlib.contextmanager
    def scratch(self):
        parent = self.root / "tmp"
        parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=parent, ignore_cleanup_errors=True) as tmp:
            yield Path(tmp)

    def meta(self, path, key):
        meta = json.loads((path / "entry.json").read_bytes())
        if meta["schema"] != SCHEMA or meta["key"] != json.loads(json.dumps(key)):
            raise ValueError("entry is for a different key")
        return meta

    def get(self, kind, key, dest):
        """Copy a verified entry to DEST and return its value, or None."""
        path = self.path(kind, key)
        if not path.is_dir():
            return None
        try:
            with tempfile.TemporaryDirectory(dir=dest.parent, prefix=".store-") as tmp:
                copy = Path(tmp) / "entry"
                clone(path, copy)
                meta = self.meta(copy, key)
                if inventory(copy / "data") != meta["files"]:
                    raise ValueError("files changed after publication")
                (copy / "data").rename(dest)
        except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as exc:
            print(f"Ignoring store entry {path}: {exc}", file=sys.stderr)
            return None
        with contextlib.suppress(OSError):
            os.utime(path / "entry.json")  # Read by prune.
        return meta["value"]

    def valid(self, path, key):
        try:
            return inventory(path / "data") == self.meta(path, key)["files"]
        except (OSError, ValueError, KeyError):
            return False

    def put(self, kind, key, sources, value, expected=None):
        """Publish {name: path}. Return False when a valid entry already exists."""
        path = self.path(kind, key)
        with self.scratch() as tmp:
            entry = tmp / "entry"
            (entry / "data").mkdir(parents=True)
            for name, source in sources.items():
                target = entry / "data" / name
                target.parent.mkdir(parents=True, exist_ok=True)
                clone(source, target)
            meta = dict(schema=SCHEMA, key=key, value=value, files=inventory(entry / "data"))
            if any(meta["files"][name] != value for name, value in (expected or {}).items()):
                raise ValueError("files changed while they were stored")
            (entry / "entry.json").write_text(json.dumps(meta, indent=1) + "\n")
            return self.publish(entry, path, key, tmp)

    def publish(self, entry, path, key, tmp):
        """Move a complete entry to PATH. Return False when a valid one is there."""
        import errno

        path.parent.mkdir(parents=True, exist_ok=True)
        for _ in range(3):
            try:
                entry.rename(path)
                return True
            except OSError as error:
                # rename never replaces a directory with files in it.
                if not path.exists():
                    if error.errno in (errno.ENOTEMPTY, errno.EEXIST):
                        continue  # The entry that blocked the rename was deleted.
                    raise
            if self.valid(path, key):
                return False
            # A damaged entry, for example from an interrupted deletion.
            with contextlib.suppress(FileNotFoundError):
                path.rename(tmp / f"damaged-{time.monotonic_ns()}")
        raise OSError(f"Cannot publish entry after three attempts: {path}")

    def entries(self):
        """Yield (name, metadata) of each entry. Skip those deleted meanwhile."""
        for path in sorted(self.root.glob("*/??/*/entry.json")):
            name = path.parent.relative_to(self.root).as_posix()
            if ENTRY.fullmatch(name):
                with contextlib.suppress(FileNotFoundError, NotADirectoryError):
                    try:
                        yield name, json.loads(path.read_bytes())
                    except ValueError as exc:
                        print(f"Ignoring store entry {path}: {exc}", file=sys.stderr)

    def adopt(self, entry, name, tmp):
        """Check an entry of another store and publish it: new, present, differs."""
        kind, _, digest_name = name.split("/")
        meta = json.loads((entry / "entry.json").read_bytes())
        key = meta["key"]
        if meta["schema"] != SCHEMA or key_digest(key) != digest_name:
            raise ValueError("entry is for a different key")
        if inventory(entry / "data") != meta["files"]:
            raise ValueError("files are missing or changed")
        path = self.path(kind, key)
        if self.publish(entry, path, key, tmp):
            return "new"
        return "present" if outcome(kind, self.meta(path, key)) == outcome(kind, meta) else "differs"

    def prune(self, days):
        limit, removed = time.time() - days * 86400, 0
        for path in [*self.root.glob("*/??/*"), *self.root.glob("tmp/*")]:
            with contextlib.suppress(FileNotFoundError):
                stamp = path / "entry.json"
                if (stamp if stamp.exists() else path).stat().st_mtime >= limit:
                    continue
                if path.parent.name != "tmp":
                    with self.scratch() as tmp:
                        path.rename(tmp / "old")
                else:
                    shutil.rmtree(path, ignore_errors=True)
                removed += 1
        return removed


# Images and reports: first by commit, since one commit can give different bytes.

CHECKED = ("default", "ui_oracle")  # Profiles for which CRUST_CHECK_BUILD has an effect.


def image_key(commit, profile, check, root=Path(".")):
    local = root / "platformio.local.ini"
    return dict(commit=commit, profile=profile, check_build=check and profile in CHECKED,
                local_ini=digest(local) if local.is_file() else None,
                host=f"{platform.system()}-{platform.machine()}")


def get_image(store, commit, profile, check, dest):
    """Copy the stored image of a commit to DEST. Return its key and value, or None twice.

    A default image must match CHECK. For ui_oracle prefer the check build, which has the
    same bytes in each folder. Older steps stored only an ordinary build of it.
    """
    for wanted in (True, False) if profile == "ui_oracle" else (check,):
        key = image_key(commit, profile, wanted)
        value = store.get("images", key, dest)
        if value is not None:
            return key, value
    return None, None


def artifacts(build):
    return {name: digest(build / name) for name in ARTIFACTS}


def clean_commit(commit):
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain"], text=True)
    if head != commit or dirty:
        raise ValueError(f"Store images only from a clean checkout of their commit {commit}")


def put_image(store, key, build, reports=None):
    """Keep the first image of a commit. Its captures are found by its hashes."""
    if key["profile"] == "default" and not key["check_build"]:
        raise ValueError("Store default images only from CRUST_CHECK_BUILD=1, others contain the branch name")
    sources = {name: build / name for name in ARTIFACTS} | (reports or {})
    hashes = artifacts(build)
    return store.put("images", key, sources, dict(artifacts=hashes, reports=sorted(reports or {})), hashes)


# Captures.

def storable(group):
    """Return the reason why a group cannot be stored, or None."""
    name = group["id"]
    if any(screen["activity"] in RADIO for screen in group["screens"]):
        return "starts the radio"
    if name.startswith(NETWORK) and name not in REPEATABLE and not name.startswith(REPEATABLE_FIXTURES):
        return "network group without proof that it repeats"
    return None


def used_radio(case):
    console = (case / "run/console.jsonl").read_text()
    return any(f"Entering activity: {name}" in console for name in RADIO)


def harness_files():
    """Hash capture.py, all it imports and all files that this code names."""
    found, queue = {}, [UI / "capture.py"]
    while queue:
        path = queue.pop().resolve()
        name = path.relative_to(ROOT).as_posix()
        if name in found:
            continue
        found[name] = digest(path)
        if path.suffix != ".py":
            continue
        for node in ast.walk(ast.parse(path.read_bytes())):
            names = []
            if isinstance(node, ast.Import):
                names = [alias.name.replace(".", "/") + ".py" for alias in node.names]
            elif isinstance(node, ast.ImportFrom) and node.module:
                names = [node.module.replace(".", "/") + ".py"]
            elif isinstance(node, ast.Constant) and isinstance(node.value, str) and len(node.value) < 200:
                names = [node.value]
            for item in names:
                if not item or "\n" in item or "\0" in item or item.startswith("/") or item.endswith(".md"):
                    continue
                for base in (path.parent, UI, ROOT / "test", ROOT):
                    candidate = (base / item).resolve()
                    if candidate.is_file() and candidate.is_relative_to(ROOT):
                        queue.append(candidate)
    return dict(sorted(found.items()))


def emulator_identity(path):
    identity = json.loads(path.read_bytes())
    for name in ("cli", "qemu", "rom", "wire_plugin", "heap_plugin"):
        if name in identity and digest(Path(identity[name])) != identity[name + "_sha256"]:
            raise ValueError(f"{name} identity mismatch")
    # Guard pairs load wire. Key its source and QEMU headers when available,
    # leaving machine-specific paths, host headers and the local build out.
    return {key: value for key, value in identity.items()
            if key + "_sha256" not in identity and key not in ("wire_plugin_sha256", "wire_host_headers_sha256")}


def gdb_identity(path):
    if not path.is_file():
        return None  # capture.py fails if a case needs it.
    version = subprocess.run([str(path), "--version"], capture_output=True, text=True, check=True).stdout
    return dict(sha256=digest(path), version=version.splitlines()[0])


def header(manifest):
    """The part of a manifest that all cases of one capture share."""
    return {key: value for key, value in manifest.items()
            if key not in ("runs", "status", "error", "host_seconds", "build", "emulator")}


def observed(run):
    return [{key: screen.get(key) for key in
             ("id", "pixels_sha256", "size", "refresh_requests", "controller_refreshes", "panel_refreshes",
              "startup", "theme", "theme_trace", "activity_observed")} for screen in run["screens"]]


# Copies between stores.

def outcome(kind, meta):
    """What must be equal in two entries with one key.

    Host times, paths, log samples and card dates differ between two captures
    of one image, also on one machine. The recheck ignores them as well.
    """
    value = meta["value"]
    if kind == "images":
        return value["artifacts"]
    return dict(header=value["header"], screens=observed(value["run"]))


def results(store):
    found = {}
    for name, meta in store.entries():
        try:
            found[name] = key_digest(outcome(name.split("/")[0], meta))
        except (KeyError, TypeError) as exc:  # A copy from the other store replaces it.
            print(f"Ignoring damaged store entry {name}: {exc}", file=sys.stderr)
    return found


def parent_entries(store, commits):
    """Names of the images of these commits and of all captures of these images."""
    entries = list(store.entries())
    images = {name: meta for name, meta in entries
              if name.startswith("images/") and meta["key"]["commit"] in commits}
    missing = set(commits) - {meta["key"]["commit"] for meta in images.values()}
    if missing:
        raise ValueError(f"No stored image of {', '.join(sorted(missing))}")
    hashes = [meta["value"]["artifacts"] for meta in images.values()]
    return sorted([*images, *(name for name, meta in entries
                              if name.startswith("captures/") and meta["key"]["artifacts"] in hashes)])


def pack(store, names, stream):
    """Write entries as a compressed tar archive. tar keeps the holes of card
    images, which are 2 GB each. rsync would read and compare them in full."""
    if not all(ENTRY.fullmatch(name) for name in names):
        raise ValueError("not a store entry")
    options = ["--no-xattrs", "--no-mac-metadata"] if sys.platform == "darwin" else ["-S", "--format=posix"]
    with store.scratch() as tmp:
        (tmp / "names").write_text("".join(name + "\n" for name in names))
        return subprocess.run(["tar", *options, "-czf", "-", "-C", str(store.root), "-T", str(tmp / "names")],
                              stdout=stream).returncode


def unpack(store, stream):
    """Publish the entries of an archive. Return {result: [names]}."""
    found = {"new": [], "present": [], "differs": [], "damaged": []}
    with store.scratch() as tmp:
        (tmp / "in").mkdir()
        code = subprocess.run(["tar", "-xzf", "-", "-C", str(tmp / "in")], stdin=stream).returncode

        def one(path):
            name = path.relative_to(tmp / "in").as_posix()
            try:
                if not ENTRY.fullmatch(name):
                    raise ValueError("not a store entry")
                return store.adopt(path, name, tmp), name
            except (OSError, ValueError, KeyError) as exc:
                print(f"Not imported: {name}: {exc}", file=sys.stderr)
                return "damaged", name

        with ThreadPoolExecutor(4) as pool:
            for result, name in pool.map(one, sorted((tmp / "in").glob("*/*/*"))):
                found[result].append(name)
    if code:
        found["damaged"].append(f"archive: tar exit {code}")
    return found


# Runs this file on the other machine. Read it from descriptor 0 without a
# buffer, so that the rest of the input stays for the command.
REMOTE = ("import os,sys;n=int(sys.argv.pop(1));s=b''\n"
          "while len(s)<n:\n"
          " b=os.read(0,n-len(s))\n"
          " if not b:sys.exit('incomplete program')\n"
          " s+=b\n"
          "f='/crust/gate_store.py';sys.argv[0]=f\n"
          "exec(compile(s,f,'exec'),{'__name__':'__main__','__file__':f})")


def peer(place, command, *args):
    """Return argv and input prefix to run a command on the store at HOST:DIR or DIR."""
    source = Path(__file__).read_bytes() if ":" in place.split("/")[0] else b""
    if not source:
        return [sys.executable, __file__, command, "--store", place, *args], b""
    host, folder = place.split(":", 1)
    if host.startswith("-") or not folder.startswith("/"):
        raise ValueError(f"use HOST:/absolute/path, not {place}")
    remote = ["python3", "-c", REMOTE, str(len(source)), command, "--store", folder, *args]
    return ["ssh", "-o", "BatchMode=yes", host,
            "PATH=/opt/homebrew/bin:$PATH exec " + shlex.join(remote)], source


def sync(store, source, dest):
    """Copy missing entries from SOURCE or to DEST. Never delete or replace one."""
    argv, prefix = peer(source or dest, "list")
    theirs = json.loads(subprocess.run(argv, input=prefix, stdout=subprocess.PIPE, check=True).stdout)
    mine = results(store)
    have, want = (theirs, mine) if source else (mine, theirs)
    differs = sorted(name for name in have.keys() & want.keys() if have[name] != want[name])
    names = sorted(have.keys() - want.keys())
    found = {"new": [], "present": [], "differs": [], "damaged": []}
    if names and source:
        argv, prefix = peer(source, "export", "--entries", "-", "--out", "-")
        with subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            process.stdin.write(prefix + json.dumps(names).encode())
            process.stdin.close()
            found = unpack(store, process.stdout)
        if process.returncode:
            found["damaged"].append(f"export: exit {process.returncode}")
    elif names:
        argv, prefix = peer(dest, "import", "--json", "-")
        with subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            process.stdin.write(prefix)
            process.stdin.flush()
            code = pack(store, names, process.stdin)
            output = process.communicate()[0]
        found = json.loads(output)
        if code:
            found["damaged"].append(f"export: exit {code}")
    found["present"] += have.keys() & want.keys() - set(differs)
    found["differs"] += differs
    return found


def report(found):
    """Print the result of a copy. A refused entry is a failure."""
    print(f"{len(found['new'])} entries copied, {len(found['present'])} already there, "
          f"{len(found['differs'])} refused, {len(found['damaged'])} damaged or incomplete")
    for name in found["differs"]:
        print(f"Refused, other content under the same key, both kept: {name}", file=sys.stderr)
    for name in found["damaged"]:
        print(f"Not copied: {name}", file=sys.stderr)
    return 1 if found["differs"] or found["damaged"] else 0


class Capture:
    def __init__(self, args):
        self.args = args
        self.store = Store(args.store)
        self.out = args.out.resolve()
        self.build = args.build.resolve()
        self.lock = threading.Lock()
        self.headers = []
        sys.path.insert(0, str(UI))
        from capture import DEFAULT_MACHINES
        from contracts import declared_cases, expected_contract
        self.suite = json.loads((UI / "screens.json").read_bytes())
        selection = {key: getattr(args, key) for key in ("machines", "orientations", "dark", "themes", "groups")
                     if getattr(args, key)}
        # Exact names can be of either machine. A selection has the default of capture.py.
        self.cases = declared_cases(self.suite, {"machines": DEFAULT_MACHINES, **selection})
        if args.cases:
            # Exact names from a plan. Each name also selects its theme.
            self.cases = declared_cases(self.suite) | declared_cases(self.suite, {"themes": list(range(5))})
            unknown = set(args.cases) - self.cases.keys()
            if unknown:
                raise ValueError(f"Undeclared cases: {sorted(unknown)}")
            self.cases = {name: self.cases[name] for name in args.cases}
        self.shared = self.environment()
        self.keys = {}
        for name, (group, machine, orientation, dark) in self.cases.items():
            contract = expected_contract(self.suite, group, machine, orientation, dark)
            # The manifest holds the same contract after a trip through JSON.
            self.keys[name] = dict(self.shared, case=name, contract=json.loads(json.dumps(contract)))

    def environment(self):
        return dict(artifacts=artifacts(self.build), harness=harness_files(),
                    emulator=emulator_identity(self.args.emulator_identity), gdb=gdb_identity(self.args.gdb),
                    host=f"{platform.system()}-{platform.machine()}")

    def jobs(self, names):
        """Split cases into capture.py calls. A call can also yield theme samples."""
        remaining, calls = dict.fromkeys(names), {}
        for name in names:
            group, machine, orientation, dark = self.cases[name]
            if "theme" not in group:
                calls.setdefault((machine, orientation, dark, None), []).append(group["id"])
                remaining.pop(name)
                for value in self.suite["theme_matrix"].get(group["id"], []):
                    remaining.pop(f"{name}-t{value}", None)
        for name in remaining:
            group, machine, orientation, dark = self.cases[name]
            calls.setdefault((machine, orientation, dark, group["theme"]), []).append(group["id"])
        size = max(1, math.ceil(sum(map(len, calls.values())) / (self.args.jobs * 4)))
        return [(selection, groups[i:i + size]) for selection, groups in calls.items()
                for i in range(0, len(groups), size)]

    def execute(self, job, directory):
        (machine, orientation, dark, theme), groups = job
        command = [sys.executable, str(UI / "capture.py"), "--build", str(self.build), "--emulator-identity",
                   str(self.args.emulator_identity.resolve()), "--gdb", str(self.args.gdb), "--out", str(directory),
                   "--machines", machine, "--orientations", str(orientation), "--dark", str(dark),
                   "--groups", *groups]
        if theme is not None:
            command += ["--themes", str(theme)]
        log = directory.with_suffix(".log")
        with log.open("w") as stream:
            code = subprocess.run(command, stdout=stream, stderr=stream).returncode
        if code:
            raise RuntimeError(f"capture failed with exit {code}, see {log}")
        return json.loads((directory / "manifest.json").read_bytes())

    def capture_all(self, names, label):
        """Run all missing cases. Finish the other calls when one fails."""
        work = self.out / label
        jobs = self.jobs(names)
        if not jobs:
            return {}, []
        work.mkdir()

        def one(item):
            index, job = item
            try:
                manifest = self.execute(job, work / f"job-{index}")
                return [(run, header(manifest), work / f"job-{index}") for run in manifest["runs"]], None
            except (OSError, ValueError, RuntimeError) as exc:
                return [], str(exc)

        with ThreadPoolExecutor(self.args.jobs) as pool:
            results = list(pool.map(one, enumerate(jobs)))
        return ({run["name"]: (run, head, root) for runs, _ in results for run, head, root in runs},
                [error for _, error in results if error])

    def save(self, name, run, head, case):
        """Store one capture. A full or missing store must not fail the check."""
        if storable(self.cases[name][0]) or used_radio(case):
            return
        try:
            self.store.put("captures", self.keys[name], {"case": case}, dict(run=run, header=head))
        except (OSError, ValueError, subprocess.CalledProcessError) as exc:
            print(f"Not stored: {name}: {exc}", file=sys.stderr)

    def fetch(self, name):
        if self.args.fresh or storable(self.cases[name][0]):
            return name, None
        with tempfile.TemporaryDirectory(dir=self.out, prefix=".fetch-") as tmp:
            value = self.store.get("captures", self.keys[name], Path(tmp) / "data")
            if value is None:
                return name, None
            (Path(tmp) / "data/case").rename(self.out / name)
        return name, value

    def run(self):
        start = time.monotonic()
        self.out.mkdir(parents=True)
        manifest = dict(schema=2, status="running", build=str(self.build), runs=[],
                        emulator=json.loads(self.args.emulator_identity.read_bytes()))
        errors, heads, runs = [], [], {}
        with ThreadPoolExecutor(self.args.jobs) as pool:
            stored = {name: value for name, value in pool.map(self.fetch, self.cases) if value}
        for name, value in stored.items():
            runs[name] = dict(value["run"], source="store")
            heads.append(value["header"])
        captured, failed = self.capture_all([name for name in self.cases if name not in stored], "new")
        errors += failed
        # A harness or build edited during the capture has no valid key.
        unchanged = self.environment() == self.shared
        if not unchanged:
            errors.append("build, harness or emulator changed during the capture")
        for name, (run, head, root) in captured.items():
            if name not in self.cases:
                continue
            if name in stored:
                # capture.py adds the theme samples of a plain case. Keep the stored one and
                # use the new one as a repeat.
                self.same(name, run, stored, root, errors)
                continue
            case = root / run["artifact_dir"]
            if run["contract"] != self.keys[name]["contract"]:
                errors.append(f"{name}: recorded contract differs from the declared case")
            elif unchanged:
                self.save(name, run, head, case)
            case.rename(self.out / name)
            runs[name] = dict(run, source="capture")
            heads.append(head)
        if any(head != heads[0] for head in heads):
            errors.append("captures have different settings")
        checked = self.recheck(stored, errors)
        missing = self.cases.keys() - runs.keys()
        if missing and not errors:
            errors.append(f"missing cases: {sorted(missing)}")
        manifest.update(heads[0] if heads else {})
        manifest.update(runs=[runs[name] for name in self.cases if name in runs],
                        status="failed" if errors else "passed",
                        host_seconds=round(time.monotonic() - start, 3),
                        store=dict(root=str(self.store.root), stored=len(stored), captured=len(captured),
                                   rechecked=checked, seed=self.args.seed))
        if errors:
            manifest["error"] = "; ".join(errors)
        (self.out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        print(f"{len(runs)} cases: {len(stored)} from the store, {len(runs) - len(stored)} captured, "
              f"{len(checked)} stored cases repeated")
        for error in errors:
            print(error, file=sys.stderr)
        return 1 if errors else 0

    def same(self, name, run, stored, root, errors):
        if observed(run) != observed(stored[name]["run"]):
            errors.append(f"{name}: the stored capture differs from its repeat in {root}, "
                          f"entry {self.store.path('captures', self.keys[name])}")

    def recheck(self, stored, errors):
        """Repeat a random part of the stored cases and require equal results."""
        count = min(len(stored), math.ceil(len(stored) * self.args.recheck / 100))
        names = sorted(random.Random(self.args.seed).sample(sorted(stored), count))
        repeated, failed = self.capture_all(names, "recheck")
        errors += failed
        for name in names:
            if name in repeated:
                self.same(name, repeated[name][0], stored, repeated[name][2], errors)
        return names


def resolve(commit):
    return subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", commit + "^{commit}"], text=True).strip()


def transfer(args):
    store = Store(args.store)
    if args.command == "list":
        print(json.dumps(results(store)))
        return 0
    if args.command == "sync":
        return report(sync(store, args.source, args.dest))
    if args.command == "import":
        with contextlib.nullcontext(sys.stdin) if args.archive == "-" else open(args.archive, "rb") as stream:
            found = unpack(store, stream)
        if args.json:
            print(json.dumps(found))
            return 0
        return report(found)
    names = json.load(sys.stdin) if args.entries else parent_entries(store, [resolve(c) for c in args.commit])
    if args.out == "-":
        return pack(store, names, sys.stdout)
    out = Path(args.out)
    with out.open("xb") as stream:
        code = pack(store, names, stream)
    if code:
        out.unlink()
        raise ValueError(f"tar exit {code}")
    print(f"{len(names)} entries, {out.stat().st_size} bytes: {out}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    capture = commands.add_parser("capture", help="capture.py with stored cases, same output")
    capture.add_argument("--build", type=Path, required=True)
    capture.add_argument("--emulator-identity", type=Path, required=True)
    capture.add_argument("--out", type=Path, required=True)
    capture.add_argument("--jobs", type=int, choices=range(1, 9), default=1)
    capture.add_argument("--machines", nargs="+", choices=["x3", "x4"], help="default: x3")
    capture.add_argument("--orientations", nargs="+", type=int, choices=range(4))
    capture.add_argument("--dark", nargs="+", type=int, choices=[0, 1])
    capture.add_argument("--themes", nargs="+", type=int, choices=range(5))
    capture.add_argument("--groups", nargs="+")
    capture.add_argument("--cases", nargs="+", help="exact case names instead of a selection")
    capture.add_argument("--gdb", type=Path,
                         default=Path.home() / ".platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb")
    capture.add_argument("--fresh", action="store_true",
                         help="capture each case, for repeats: a stored capture is not a second reading")
    capture.add_argument("--recheck", type=float, default=2, help="percent of stored cases to repeat")
    capture.add_argument("--seed", type=int, default=None, help="choose the same repeats again")
    for name, text in (("put-image", "store a build of the clean HEAD"),
                       ("get-image", "copy the image of a commit to a new directory")):
        command = commands.add_parser(name, help=text)
        command.add_argument("--profile", required=True)
        command.add_argument("--commit", default="HEAD")
        if name == "put-image":
            command.add_argument("--build", type=Path, required=True)
            command.add_argument("--report", type=Path, nargs="+", default=[], help="files or directories to keep")
        else:
            command.add_argument("--out", type=Path, required=True)
    prune = commands.add_parser("prune", help="delete entries not used for some days")
    prune.add_argument("--days", type=float, required=True)
    copy = commands.add_parser("sync", help="copy missing entries between two stores, delete nothing")
    side = copy.add_mutually_exclusive_group(required=True)
    side.add_argument("--from", dest="source", metavar="[HOST:]DIR", help="copy from this store")
    side.add_argument("--to", dest="dest", metavar="[HOST:]DIR", help="copy to this store")
    export = commands.add_parser("export", help="write the images and captures of a parent to one archive")
    what = export.add_mutually_exclusive_group(required=True)
    what.add_argument("--commit", nargs="+")
    what.add_argument("--entries", choices=["-"], help="entry names as JSON on standard input, used by sync")
    export.add_argument("--out", required=True, help="new .tar.gz file, or - for standard output")
    load = commands.add_parser("import", help="add the entries of an archive")
    load.add_argument("archive", help="file, or - for standard input")
    load.add_argument("--json", action="store_true", help="print the names of all entries, used by sync")
    commands.add_parser("list", help="print entry names and result digests as JSON, used by sync")
    for command in commands.choices.values():
        command.add_argument("--store", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "prune":
        print(f"{Store(args.store).prune(args.days)} entries removed")
        return 0
    if args.command in ("sync", "export", "import", "list"):
        try:
            return transfer(args)
        except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as exc:
            print(f"{args.command} failed: {exc}", file=sys.stderr)
            return 1
    if args.command == "capture":
        if not 0 <= args.recheck <= 100:
            parser.error("recheck is a percentage")
        if args.cases and (args.groups or args.themes or args.machines or args.orientations or args.dark):
            parser.error("use either --cases or a selection")
        if args.out.exists():
            parser.error(f"output already exists: {args.out}")
        if args.seed is None:
            args.seed = random.SystemRandom().randrange(1 << 32)
        try:
            return Capture(args).run()
        except (ValueError, FileNotFoundError) as exc:
            parser.error(str(exc))
    commit = resolve(args.commit)
    check = os.getenv("CRUST_CHECK_BUILD") == "1"
    store = Store(args.store)
    if args.command == "get-image":
        if args.out.exists():
            parser.error(f"output already exists: {args.out}")
        args.out.resolve().parent.mkdir(parents=True, exist_ok=True)
        _, value = get_image(store, commit, args.profile, check, args.out.resolve())
        if value is None:
            print(f"No stored image for {json.dumps(image_key(commit, args.profile, check))}", file=sys.stderr)
            return 1
        print(json.dumps(value["artifacts"], indent=2))
        return 0
    try:
        clean_commit(commit)
        new = put_image(store, image_key(commit, args.profile, check), args.build, {path.name: path for path in args.report})
    except (ValueError, FileNotFoundError) as exc:
        parser.error(str(exc))
    print("stored" if new else "kept the image that this commit already has")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
