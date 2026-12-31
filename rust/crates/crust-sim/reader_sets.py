"""Verify and replay sealed X3 Reader sets without changing their contents."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import errno
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

# A missing index in the ordered list represents zeros up to the logical EOF.
BLOCK = 256 * 1024
ZERO = bytes(BLOCK)
CARD = re.compile(r"(?:(?:stock|rename)/)?cards/[^/]+/(?:input|card)\.img")
SHA = re.compile(r"[0-9a-f]{64}")
JOBS = 4
CHECKOUT = Path(__file__).resolve().parents[3]


def inventory(root):
    seal = root / "SHA256SUMS"
    raw = seal.read_bytes()
    entries = {}
    for line in raw.decode().splitlines():
        digest, _, name = line.partition("  ")
        path = root / name
        if (not SHA.fullmatch(digest) or not name or name in entries or path.resolve() != path
                or root not in path.parents or path.relative_to(root).as_posix() != name):
            raise ValueError(f"bad evidence entry: {line}")
        entries[name] = digest
    actual = {p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file() and p != seal}
    if missing := entries.keys() - actual:
        raise ValueError(f"missing file: {min(missing)}")
    if added := actual - entries.keys():
        raise ValueError(f"added file: {min(added)}")
    if not entries:
        raise ValueError("empty seal")
    return hashlib.sha256(raw).hexdigest(), entries


def index_path(root):
    return root.parent / "blocks" / (root.name + ".json")


def whole(stream, index):
    """Hash the exact same bytes for the seal and any new block list."""
    if not index:
        return hashlib.file_digest(stream, "sha256").hexdigest(), None
    total = hashlib.sha256()
    blocks = []
    data = bytearray(BLOCK)
    offset = 0
    while n := stream.readinto(data):
        block = data if n == BLOCK else data[:n]
        total.update(block)
        if block != ZERO[:n]:
            blocks.append([offset // BLOCK, hashlib.sha256(block).hexdigest()])
        offset += n
    return total.hexdigest(), {"length": offset, "blocks": blocks}


def extents(fd, size):
    """Return all block numbers touching data, or None if holes cannot be established."""
    if not size or not hasattr(os, "SEEK_HOLE") or not hasattr(os, "SEEK_DATA"):
        return None
    blocks = set()
    try:
        # A dense file and a filesystem reporting all bytes as data both require a full read.
        if os.lseek(fd, 0, os.SEEK_HOLE) == size:
            return None
        pos = 0
        while pos < size:
            try:
                start = os.lseek(fd, pos, os.SEEK_DATA)
            except OSError as error:
                if error.errno == errno.ENXIO:  # All remaining bytes are a hole.
                    break
                raise
            end = os.lseek(fd, start, os.SEEK_HOLE)
            if not pos <= start < end <= size:
                return None
            blocks.update(range(start // BLOCK, (end - 1) // BLOCK + 1))
            pos = end
    except OSError:
        return None
    return blocks


def load_index(root, seal, entries):
    path = index_path(root)
    try:
        obj = json.loads(path.read_bytes())
        if obj["seal"] != seal:
            raise ValueError(f"stale binding {obj['seal']}, expected {seal}")
        cards = obj["cards"]
        if obj["version"] != 1 or obj["block_size"] != BLOCK or not isinstance(cards, dict) or set(cards) != {
                name for name in entries if CARD.fullmatch(name)}:
            raise ValueError("unexpected block list format or card inventory")
        for name, record in cards.items():
            size = record["length"]
            if type(size) is not int or size < 0:
                raise ValueError(f"invalid length for {name}")
            last = -1
            for i, digest in record["blocks"]:
                if type(i) is not int or i <= last or i * BLOCK >= size or not SHA.fullmatch(digest):
                    raise ValueError(f"invalid block list for {name}")
                last = i
        return cards
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as error:
        print(f"{path}: {error}, using whole reads", file=sys.stderr)
        return {}


def sparse(stream, name, record, size):
    if size != record["length"]:
        print(f"{name}: length {size}, expected {record['length']}, using whole read", file=sys.stderr)
        return None
    data = extents(stream.fileno(), size)
    if data is None:
        print(f"{name}: no hole information, using whole read", file=sys.stderr)
        return None
    expected = dict(record["blocks"])
    count = 0
    # Compare both directions. An indexed nonzero block may now be a hole.
    for i in sorted(data | expected.keys()):
        offset = i * BLOCK
        if i not in data:
            raise ValueError(f"{name}: missing data block {i}")
        n = min(BLOCK, size - offset)
        stream.seek(offset)
        block = stream.read(n)
        if len(block) != n:
            raise ValueError(f"{name}: short read at {offset}")
        count += n
        if i not in expected:
            if block != ZERO[:n]:
                raise ValueError(f"{name}: nonzero byte in zero block {i}")
        elif hashlib.sha256(block).hexdigest() != expected[i]:
            raise ValueError(f"{name}: changed data block {i}")
    return count


def verify(root, *, index=False, full=False):
    root = root.resolve()
    seal, entries = inventory(root)
    cached = {} if index or full else load_index(root, seal, entries)

    def check(name):
        with (root / name).open("rb") as stream:
            size = os.fstat(stream.fileno()).st_size
            if name in cached:
                count = sparse(stream, name, cached[name], size)
                if count is not None:
                    return size, count, None
                stream.seek(0)
            digest, record = whole(stream, index and CARD.fullmatch(name))
            if digest != entries[name]:
                raise ValueError(f"{name}: whole SHA-256 differs")
            return size, size, record

    cards = {}
    total = read = 0
    with ThreadPoolExecutor(max_workers=JOBS) as pool:
        for name, (size, count, record) in zip(entries, pool.map(check, entries)):
            total += size
            read += count
            if record is not None:
                cards[name] = record
    # Publish only after the entire seal, including non-card files, has passed.
    if index:
        path = index_path(root)
        path.parent.mkdir(exist_ok=True)
        with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False) as out:
            json.dump(dict(version=1, seal=seal, block_size=BLOCK, cards=cards), out)
        os.replace(out.name, path)
        print(f"indexed {len(cards)} cards in {path} for {seal}")
    print(f"verified {len(entries)} files, read {read} of {total} bytes", flush=True)

# The first two wrappers predate complete.txt. Keep their exact order and check
# every name against both recorded result rows before requesting a replay.
LEGACY = {
    "read72a": [f"x3-o0-d{dark}-reader-{group}" for dark in (0, 1) for group in ("stylesheets", "indexing")],
    "read73": [f"x3-{variant}-reader{suffix}" for variant in ("o0-d0", "o0-d1", "o1-d0")
               for suffix in ("", "-popups", "-status-book", "-status-chapter", "-status-cjk", "-status-hidden")],
}
# Counts and labels are the success contracts of the sealed replay.sh files.
# Pin the recording tools even when the current producers happen to match.
# None means a new set whose receipts still belong to this checkout.
X74 = "9b56a210789576fbf7e1250108af77c767754be5"
SETS = {
    "read72a": (4, "READ72A", "Reader page", X74),
    "read73": (18, "MENU73", "Reader", X74),
    "full73": (240, "FULL73", "Reader", X74),
    "r2p74": (96, "R2P74", "Reader", X74),
    "x74": (34, "X74", "Reader", X74),
    "files79": (24, "FP79", "Files", "1fb8f21cbfa5b2c2625ddc8ebd7ea953e023e715"),
    "r3h75": (8, "R3H75", "Reader", "eb606f3f835385d810154f49b578438eaf5a85c1"),
}


def roster(root, runs):
    if root.name not in SETS:
        raise ValueError(f"unknown Reader set: {root.name}")
    count, label, family, revision = SETS[root.name]
    names = LEGACY.get(root.name)
    if names is None:
        names = (root / "complete.txt").read_text().splitlines()
    if len(names) != count or len(set(names)) != count:
        raise ValueError(f"expected {count} distinct completed names")
    lines = (root / "results.tsv").read_text().splitlines(keepends=True)
    if len(lines) != count * 4:
        raise ValueError("expected two recorded runs per name")
    expected = []
    for i, name in enumerate(names):
        pair = lines[i * 4:i * 4 + 4]
        for n in (1, 2):
            if not pair[2 * n - 1].startswith(f"{name}\t{n}\t"):
                raise ValueError(f"recorded roster differs at row {i + 1}, expected {name} run {n}")
        expected.append("".join(pair[:2 * runs]))
    return names, expected, f"{label} passed {count} {family} rows", revision


@contextmanager
def generation(revision):
    if revision is None:
        yield CHECKOUT
        return
    git = ["git", "-C", CHECKOUT, "--no-lazy-fetch"]
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError(f"invalid recording revision {revision}")
    check = subprocess.run([*git, "merge-base", "--is-ancestor", revision, "HEAD"],
                           stderr=subprocess.DEVNULL)
    if check.returncode == 1:
        raise ValueError(f"recording revision {revision} is not an ancestor of HEAD")
    if check.returncode:
        raise ValueError(f"missing recording revision {revision} in {CHECKOUT}")
    with tempfile.TemporaryDirectory(prefix="reader-generation-") as directory:
        root = Path(directory)
        archive = root / "tools.tar"
        for command in ([*git, "archive", "--output", archive, revision, "test", "scripts"],
                        ["tar", "-xf", archive, "-C", root]):
            if subprocess.run(command).returncode:
                raise ValueError(f"cannot extract recording revision {revision}")
        yield root


def run(root, tools, build, runs):
    names, expected, message, revision = roster(root, runs)
    runner = Path(__file__).with_name("files_run.py")

    def partition(i):
        command = [sys.executable, "-B", "-u", runner, "--tools", tools, "--build", build, "--heap", "259128",
                   "--recordings", root, "--runs", str(runs), *names[i::JOBS]]
        if root.name == "files79":
            command.extend(["--lane", "files79"])
        result = subprocess.run(command, text=True, capture_output=True, env=environment)
        if result.returncode:
            reason = result.stderr.strip() or f"runner exited {result.returncode} in partition {i}"
            if revision is None and "stale receipt source" in reason:
                reason += f"\n{root.name} needs a generation in the reader_sets.py roster"
            raise ValueError(reason)
        return result.stdout

    with generation(revision) as source:
        environment = dict(os.environ, CRUST_SIM_RECORDING_ROOT=str(source))
        with ThreadPoolExecutor(max_workers=JOBS) as pool:
            outputs = list(pool.map(partition, range(JOBS)))
    # Reassemble in sealed order, including the runner's human-readable lines.
    streams = [iter(text.splitlines(keepends=True)) for text in outputs]
    for i, (name, target) in enumerate(zip(names, expected)):
        actual = "".join(next(streams[i % JOBS], "") for _ in range(2 * runs))
        if actual != target:
            raise ValueError(f"{name}: expected {target!r}, got {actual!r}")
        print(actual, end="")
    if any(next(stream, "") for stream in streams):
        raise ValueError("unexpected trailing replay output")
    print(message, "twice" if runs == 2 else "once")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("verify", "index", "run"):
        sub = commands.add_parser(command)
        sub.add_argument("root", type=Path)
        if command != "index":
            sub.add_argument("--full", action="store_true")
        if command == "run":
            sub.add_argument("--tools", type=Path, required=True)
            sub.add_argument("--build", type=Path, required=True)
            sub.add_argument("--runs", type=int, choices=(1, 2), required=True)
    args = parser.parse_args()
    root = args.root.resolve()
    verify(root, index=args.command == "index", full=getattr(args, "full", False))
    if args.command == "run":
        run(root, args.tools, args.build, args.runs)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(str(error))
