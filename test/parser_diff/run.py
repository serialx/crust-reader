#!/usr/bin/env python3
"""Compare xp-core on the same public fixture mutations at two Git commits.

Run from any directory. --output saves the exact inputs and transcripts.
--replay verifies determinism. --plant changes a refusal only in the second
archive, and is expected to report a difference (exit 1, setup/crash exit 2).
Repeat --skip TARGET to omit incompatible adapters from both host binaries
and the corpus. Skipping txt still plants the fault when --plant is set.
Use --check-corpus with J5M as parent to check the shortest refusal examples.
The public fixture recipes and driver come from this checkout for both sides.

Example: python3 test/parser_diff/run.py 819a93eca HEAD --replay --check-corpus
"""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import random
import runpy
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
TEST = HERE.parent
ROOT = TEST.parent
CORPUS = json.loads((HERE / "corpus.json").read_text())


def edit(data, offset, width, value, order="little"):
    assert 0 <= offset <= len(data) - width
    return data[:offset] + value.to_bytes(width, order) + data[offset + width:]


def variants(data, rng, boundaries=(), lengths=(), signatures=(), order="little"):
    """Every byte boundary for small records, plus random cuts for larger inputs."""
    yield "full", data
    cuts = {0, len(data) - 1, *boundaries}
    if len(data) <= 512:
        cuts.update(range(len(data)))
    cuts.update(rng.randrange(len(data)) for _ in range(16))
    for n in sorted(cuts):
        if 0 <= n < len(data):
            yield f"cut-{n}", data[:n]
    for offset, width in lengths:
        limit = (1 << (8 * width)) - 1
        for v in (0, limit, len(data) + 1):
            if v <= limit:
                yield f"field-{offset}-{v}", edit(data, offset, width, v, order)
    for pos in signatures:
        yield f"swap-{pos}", data[:pos] + data[pos:pos + 2][::-1] + data[pos + 2:]


def txt_cases(spec, rng):
    raw = (TEST / spec["source"]).read_bytes()
    line = next(row for row in raw.splitlines(True) if row.startswith(spec["line"].encode()))
    for name, data in variants(line, rng):
        yield name, "stream", data
    for end in sorted({8191, 8192, 8193, *(rng.randrange(8191) for _ in range(16))}):
        yield f"buffer-{end}", "stream", raw[:end]
    yield "bytewise", "bytewise", line
    for mode in ("read-error", "short-write"):
        yield mode, mode, b""
    for exists in (0, 1):
        for fail in [0] + spec["refuse"]:
            if (exists, fail) in ((0, 2), (1, 1)):
                continue
            yield f"cache-{exists}-{fail}", f"cache:{exists}:{fail}", b""
    tag = spec["tag"].encode()
    with gzip.open(TEST / spec["cache"]) as golden:
        prefix = next(bytes.fromhex(row.decode())[:79] for row in golden
                      if tag.hex().encode() in row and len(row) >= 158)
    for name, data in variants(prefix, rng, signatures=[0, prefix.index(tag)]):
        yield f"header-{name}", "validate", data
    for fail in ("no-html", "no-raw", "size-changed", "absent"):
        yield fail, fail, tag


def one_member(book, member):
    # Keep the original header, compressed payload and directory bytes. Only
    # rebase offsets and counts, so zlib versions cannot change the inputs.
    raw = book.read_bytes()
    with zipfile.ZipFile(book) as z:
        item = z.getinfo(member)
        central = z.start_dir
        for info in z.infolist():
            n, extra, comment = struct.unpack_from("<HHH", raw, central + 28)
            end = central + 46 + n + extra + comment
            if info == item:
                break
            central = end
    start = item.header_offset
    assert not item.flag_bits & 8
    payload = 30 + sum(struct.unpack_from("<HH", raw, start + 26))
    local = raw[start:start + payload + item.compress_size]
    directory = edit(raw[central:end], 42, 4, 0)
    tail = raw[raw.rindex(b"PK\x05\x06"):]
    tail = tail[:8] + struct.pack("<HHII", 1, 1, len(directory), len(local)) + tail[20:]
    return local + directory + tail, payload, len(local), len(local) + len(directory)


def zip_cases(spec, rng):
    # Exercise multiple directory entries as well as the minimal isolations.
    book = TEST / spec["source"]
    yield "whole", spec["members"][-1], book.read_bytes()
    for member in spec["members"]:
        data, start, cd, end = one_member(TEST / spec["source"], member)
        fields = [(18, 4), (22, 4), (26, 2), (28, 2),
                  (cd + 10, 2), (cd + 20, 4), (cd + 24, 4), (cd + 28, 2),
                  (cd + 30, 2), (cd + 32, 2), (cd + 42, 4), (end + 8, 2),
                  (end + 10, 2), (end + 12, 4), (end + 16, 4), (end + 20, 2)]
        for name, blob in variants(data, rng, lengths=fields, signatures=[0, cd, end]):
            yield f"{member}-{name}", member, blob
        # Keep EOCD reachable when testing a short directory or payload.
        for n in range(cd, end):
            yield f"{member}-central-{n-cd}", member, data[:n] + data[end:]
        # Rebase the central directory so a truncated local header is read.
        for n in range(1, start):
            local = data[:n] + data[cd:]
            yield f"{member}-local-{n}", member, edit(local, n + end - cd + 16, 4, n)
        for n in (0, 1, cd - start - 1):
            yield f"{member}-short-{n}", member, edit(data, cd + 20, 4, n)
        for mode in ("deny", "deny-first", "deny-second", "init-error",
                     "short-write", "read-error", "entry-error"):
            yield f"{member}-{mode}", member + ":" + mode, data


def page_cases(spec, rng):
    fixtures = runpy.run_path(str(TEST / spec["source"]))["cases"]()
    pages = {x["name"]: bytes.fromhex(x["hex"]) for x in fixtures}
    for name in spec["cases"]:
        data = pages[name]
        if name == "valid-line":
            fields = [(0, 2), (7, 2), (10, 2), (12, 2), (30, 2), (32, 2),
                      (44, 4), (48, 4), (81, 2), (83, 2)]
            for key, blob in variants(data, rng, lengths=fields):
                yield f"line-{key}", "decode", blob
            yield "short-arena", "short", data
            yield "two-pages", "decode", data + pages["valid-empty"]
        else:
            yield name, "decode", data
            for n in range(len(data)):
                yield f"{name}-cut-{n}", "decode", data[:n]


def extra_cases(spec, rng):
    for mode, path in spec.items():
        src, _, member = path.partition("#")
        if member:
            with zipfile.ZipFile(TEST / src) as z:
                data = z.read(member)
        else:
            data = (TEST / src).read_bytes()
        options = {}
        if mode == "png":
            fields = [(16, 4), (20, 4)]
            at = 8
            while at < len(data):
                fields.append((at, 4))
                at += 12 + int.from_bytes(data[at:at + 4], "big")
            options = dict(signatures=[0, 12], lengths=fields, order="big")
        elif mode == "gif":
            options = dict(signatures=[0], lengths=[(6, 2), (8, 2), (30, 2), (32, 2), (36, 1)])
        elif mode == "sdfont":
            # The loader reads the directory and intervals, never the glyph bitmaps.
            data = gzip.decompress(data)
            count = int.from_bytes(data[36:40], "little")
            start = int.from_bytes(data[56:60], "little")
            data = data[:start + 12 * count]
            fields = [(8, 2), (12, 1), (32, 1), (36, 4), (40, 4), (49, 2),
                      (51, 2), (56, 4), (64, 4), (68, 4), (72, 4)]
            options = dict(signatures=[0], lengths=fields)
        elif mode in ("raw", "zlib"):
            options = dict(signatures=[0], boundaries=[1, 2, 3, len(data) - 4])
        else:
            options = dict(boundaries=range(len(data)), signatures=[0])
        for name, blob in variants(data, rng, **options):
            yield f"{mode}-{name}", mode, blob


GENERATORS = {"txt": txt_cases, "zip": zip_cases, "page": page_cases}
for family in ("xml", "opf", "nav", "css", "inflate", "png", "gif", "json", "sdfont"):
    GENERATORS[family] = extra_cases


def inputs(seed, targets=GENERATORS):
    for family in targets:
        generate = GENERATORS[family]
        seen = set()
        for name, mode, data in generate(CORPUS[family], random.Random(f"{seed}:{family}")):
            if (mode, data) in seen:
                continue
            seen.add((mode, data))
            yield f"{family}/{name} {mode} {data.hex()}\n".encode()


def build(rev, root, plant, targets):
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", rev + "^{commit}"],
        cwd=ROOT, text=True).strip()
    root.mkdir()
    archive = root / "src.tar"
    subprocess.run(["git", "archive", "-o", archive, commit, "rust",
                    "scripts/gen_i18n.py", "lib/I18n/translations"], cwd=ROOT, check=True)
    subprocess.run(["tar", "-xf", archive], cwd=root, check=True)
    crate = root / "rust/crates/xp-core/src"
    if plant:
        source = crate / "book_io/txt.rs"
        old = "return -1;"
        text = source.read_text()
        if text.count(old) != 1:
            raise ValueError("TXT refusal plant needs exactly one site")
        source.write_text(text.replace(old, "return -91;"))
    (crate / "bin").mkdir(exist_ok=True)
    shutil.copyfile(HERE / "driver.rs", crate / "bin/parser_diff.rs")
    target = root / "target"
    # Only the host binary receives these flags. Build the archived library
    # with its original features, including when an adapter cannot compile.
    names = ", ".join(json.dumps(name) for name in GENERATORS)
    flags = ["--check-cfg", f"cfg(parser, values({names}))"]
    # The same driver also builds against revisions before the CPSH header check.
    flags.extend(["--check-cfg", "cfg(sdfont_reader_size)"])
    if "sdfont" in targets and "fn size(&self)" in (crate / "sdfont/parser.rs").read_text():
        flags.extend(["--cfg", "sdfont_reader_size"])
    for name in targets:
        flags.extend(["--cfg", f'parser="{name}"'])
    subprocess.run(["cargo", "rustc", "--offline", "--locked", "-q", "-p", "xp-core",
                    "--bin", "parser_diff", "--target-dir", target, "--", *flags],
                   env=dict(os.environ, RUSTC_BOOTSTRAP="1", XP_I18N_STRIP_UNUSED="0"),
                   cwd=root / "rust", check=True)
    return target / "debug/parser_diff"


def execute(binary, wire, output):
    with wire.open("rb") as src, output.open("wb") as dst:
        try:
            status = subprocess.run([binary], stdin=src, stdout=dst, timeout=90).returncode
        except subprocess.TimeoutExpired:
            status = "timeout"
    lines = output.read_bytes().splitlines()
    cases = wire.read_bytes().splitlines()
    for index, case in enumerate(cases):
        line = lines[index] if index < len(lines) else b""
        key = case.split(b" ", 1)[0]
        if not line.startswith(key + b" ") or not line.partition(b" consumed=")[2].isdigit():
            last = line or (lines[-1] if lines else b"")
            raise ValueError(f"{output.name}: driver exit {status}, input {case!r}, "
                             f"last transcript line {last!r}")
    if status or len(lines) != len(cases):
        raise ValueError(f"{output.name}: driver exit {status}, last input {cases[-1]!r}, "
                         f"last transcript line {lines[-1:]!r}")
    return lines


def check_corpus(wire, rows, targets):
    # A witness is the shortest generated input in its family with this
    # result or diagnostic, not an assertion about all possible byte strings.
    sizes = {}
    by_id = {}
    for case, row in zip(wire.read_text().splitlines(), rows):
        key, _, payload = case.split(" ")
        sizes[key] = len(payload) // 2
        by_id[key] = row
    witnesses = {key: markers for key, markers in CORPUS["witnesses"].items()
                 if key.split("/", 1)[0] in targets}
    for key, markers in witnesses.items():
        family = key.split("/")[0] + "/"
        for marker in markers:
            token = marker.encode()
            if token not in by_id.get(key, b""):
                raise ValueError(f"{key} no longer reaches {marker!r}")
            for other, size in sizes.items():
                if size < sizes[key] and other.startswith(family) and token in by_id[other]:
                    raise ValueError(f"{other} is shorter than {key} for {marker!r}")
    print("witnesses", len(witnesses), "checks", sum(map(len, witnesses.values())))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("parent")
    ap.add_argument("candidate")
    ap.add_argument("--seed", type=int, default=CORPUS["seed"])
    ap.add_argument("--output", type=Path)
    ap.add_argument("--plant", action="store_true")
    ap.add_argument("--replay", action="store_true")
    ap.add_argument("--check-corpus", action="store_true")
    ap.add_argument("--skip", action="append", choices=tuple(GENERATORS), default=[],
                    help="exclude this parser from both builds and inputs (repeatable)")
    args = ap.parse_args()
    targets = [key for key in GENERATORS if key not in args.skip]
    if not targets:
        ap.error("at least one parser must remain")
    for key in GENERATORS:
        if key in args.skip:
            print(key, "not comparable (skipped)", flush=True)
    with tempfile.TemporaryDirectory(prefix="parser-diff-") as tmp:
        scratch = Path(tmp)
        out = args.output.resolve() if args.output else scratch
        out.mkdir(parents=True, exist_ok=True)
        wire = out / "inputs.txt"
        wire.write_bytes(b"".join(inputs(args.seed, targets)))
        keys = [row.split(b" ", 1)[0] for row in wire.read_bytes().splitlines()]
        if len(set(keys)) != len(keys):
            raise ValueError("duplicate input ID")
        if args.replay and wire.read_bytes() != b"".join(inputs(args.seed, targets)):
            raise ValueError("input generation changed on replay")
        parent = build(args.parent, scratch / "parent", False, targets)
        candidate = (parent if not args.plant and args.parent == args.candidate
                     else build(args.candidate, scratch / "candidate", args.plant, targets))
        left = execute(parent, wire, out / "parent.txt")
        right = execute(candidate, wire, out / "candidate.txt")
        if args.replay:
            for side, binary, expected in (("parent", parent, left),
                                           ("candidate", candidate, right)):
                if execute(binary, wire, out / (side + "-replay.txt")) != expected:
                    raise ValueError(f"{side} transcript changed on replay")
        for n, (a, b) in enumerate(zip(left, right)):
            if a != b:
                print("input", wire.read_text().splitlines()[n])
                print("parent", a.decode())
                print("candidate", b.decode())
                return 1
        if args.check_corpus:
            check_corpus(wire, left, targets)
        for key in targets:
            rows = [row for row in left if row.startswith(key.encode() + b"/")]
            if not rows:
                raise ValueError("no cases for " + key)
            print(key, len(rows), hashlib.sha256(b"\n".join(rows)).hexdigest())
        print("equal", len(left), "seed", args.seed)
        return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        sys.exit(2)
