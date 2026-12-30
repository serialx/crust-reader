#!/usr/bin/env python3
"""Compare complete production Section files against the captured C++ oracle."""

import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import posixpath
import struct
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import unquote
import xml.etree.ElementTree as ET
from zipfile import ZipFile


HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent


def resolve(base, href):
    path, _, anchor = unquote(href).partition("#")
    return posixpath.normpath(posixpath.join(posixpath.dirname(base), path)), anchor


def prepare(epub, destination):
    with ZipFile(epub) as archive:
        for name in archive.namelist():
            path = PurePosixPath(name)
            if path.is_absolute() or ".." in path.parts:
                raise ValueError(f"Unsafe ZIP member: {name}")
        archive.extractall(destination / "book")
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        opf = container.find(".//{*}rootfile").attrib["full-path"]
        package = ET.fromstring(archive.read(opf))
        items = {item.attrib["id"]: item.attrib for item in package.findall("{*}manifest/{*}item")}
        spine_element = package.find("{*}spine")
        spine = []
        for itemref in spine_element:
            item = items[itemref.attrib["idref"]]
            if item["media-type"] != "application/xhtml+xml":
                raise ValueError(f"Unsupported spine type in {epub}: {item}")
            spine.append(resolve(opf, item["href"])[0])
        css = [resolve(opf, item["href"])[0] for item in items.values() if item["media-type"] == "text/css"]
        language = package.findtext("{*}metadata/{*}language", "")
        toc = []
        ncx_id = spine_element.get("toc")
        if ncx_id:
            ncx_path = resolve(opf, items[ncx_id]["href"])[0]
            ncx = ET.fromstring(archive.read(ncx_path))
            toc = [resolve(ncx_path, node.attrib["src"]) for node in ncx.findall(".//{*}navPoint/{*}content")]
        else:
            nav_item = next((item for item in items.values() if "nav" in item.get("properties", "").split()), None)
            if nav_item:
                nav_path = resolve(opf, nav_item["href"])[0]
                nav = ET.fromstring(archive.read(nav_path))
                for element in nav.findall(".//{*}nav"):
                    if "toc" in element.get("{http://www.idpf.org/2007/ops}type", "").split():
                        toc = [resolve(nav_path, node.attrib["href"]) for node in element.findall(".//{*}a")]
                        break
        lines = [f"language\t{language}"]
        lines.extend(f"spine\t{path}" for path in spine)
        lines.extend(f"css\t{path}" for path in css)
        lines.extend(f"toc\t{spine.index(path)}\t{anchor}" for path, anchor in toc if path in spine)
        if any("\n" in line or "\r" in line for line in lines):
            raise ValueError("Fixture metadata contains line breaks")
        (destination / "manifest.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8")
        return spine


def collect(dump, kinds):
    results = {kind: ({}, []) for kind in kinds}
    for epub in sorted((REPO / "test/epubs").glob("*.epub")):
        with tempfile.TemporaryDirectory(prefix="crosspoint-section-") as temporary:
            root = Path(temporary)
            spine = prepare(epub, root)
            result = subprocess.run([str(dump), str(root)], text=True, capture_output=True, check=True)
            records = [line.split("\t") for line in result.stdout.splitlines()]
            if len(records) != len(spine) * 3:
                raise ValueError(f"Missing sections for {epub.name}: {result.stdout}")
            for config, index, pages, size in records:
                name = f"{epub.stem}/{config}/{index}.bin"
                data = (root / "output" / config / f"{index}.bin").read_bytes()
                if len(data) != int(size):
                    raise ValueError(f"Short section: {name}")
                for kind, (sections, inventory) in results.items():
                    path = (root / "output" / config / index).with_suffix("." + kind)
                    record = data if kind == "bin" else path.read_bytes()
                    key = name.removesuffix(".bin") + "." + kind
                    sections[key] = record
                    inventory.append({"section": key, "spine": spine[int(index)], "pages": int(pages),
                                      "bytes": len(record), "sha256": hashlib.sha256(record).hexdigest()})
            print(f"{epub.name}: {len(spine)} spine items, {len(records)} sections")
    return results


def compact_layout(data):
    """Keep all digests and a stable diagnostic sample; never drop coverage."""
    parts = []
    seen_split = False
    for index, chunk in enumerate(data.split(b"paragraph\t")[1:]):
        chunk = b"paragraph\t" + chunk
        lines = chunk.splitlines()
        split = b"\nsplit\t" in chunk
        special = (b"\nreordered-gaps\t" in chunk or
                   any(line.startswith(b"output\t") and line.split(b"\t")[-1] for line in lines) or
                   sum(line.startswith(b"token\t") for line in lines) > 100)
        keep = special or index % 8 == 0 or (split and not seen_split)
        seen_split |= split
        digest = hashlib.sha256(chunk).hexdigest().encode()
        parts.append(b"layout-call\t" + str(index + 1).encode() + b"\t" + digest + b"\n")
        if keep:
            parts.append(chunk)
    return b"".join(parts)


def write_archive(path, sections):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name, data in sorted(sections.items()):
            entry = tarfile.TarInfo(name)
            entry.size = len(data)
            archive.addfile(entry, io.BytesIO(data))
    path.write_bytes(gzip.compress(buffer.getvalue(), compresslevel=9, mtime=0))


def read_archive(path):
    with tarfile.open(path, "r:gz") as archive:
        return {entry.name: archive.extractfile(entry).read() for entry in archive if entry.isfile()}


# Only services whose paragraph owner moved into Rust lose C++ trace records.
RUST_PARAGRAPH_OPS = frozenset(b"Paragraph." + name for name in (
    b"paragraphExists", b"isEmpty", b"size", b"getBlockStyle", b"setBlockStyle",
    b"suppressFirstLineIndent", b"ensureRubyCapacity", b"addLinkTarget",
    b"linkTargetMatches", b"sizeSlotFor", b"getWordStyleAt", b"getRubyTextAt",
    b"setRubyGroupAt", b"setRubyForWordAt", b"addWord",
    # M10 assembly and scalar queries now run directly inside Rust. Nested font
    # metric records/replies remain observable and are deliberately retained.
    b"addPendingFootnote", b"addTableBytes", b"applyParagraphDirection",
    b"bodyAscender", b"bodyIsSdFont", b"bodySpaceWidth", b"bodyTextAdvance",
    b"boxAtDepth", b"bufferedTableWords", b"clearTableCells", b"createParagraph",
    b"extractedWords", b"hadDroppedWords", b"measureTableAtCurrentPosition",
    b"pageHeight", b"pageWidth", b"reserveTableCells", b"resetExtractedWords",
    b"resetFirstLineIndent", b"resetParagraph", b"resetTableBytes", b"setTableRtl",
    b"setTableStacked", b"tableBytes", b"tableStacked",
))


def filter_paragraph_ops(data):
    """Remove migrated paragraph requests and their immediately following replies."""
    result = []
    paragraph = False
    for line in data.splitlines(keepends=True):
        if line.rstrip(b"\r\n").split(b"\t", 1)[0] in RUST_PARAGRAPH_OPS:
            paragraph = True
            continue
        if paragraph and line.startswith(b"Reply\t"):
            paragraph = False
            continue
        paragraph = False
        result.append(line)
    return b"".join(result)


def compare(expected, actual):
    if expected.keys() != actual.keys():
        raise ValueError(f"Section set changed: missing={sorted(expected.keys() - actual.keys())}, "
                         f"added={sorted(actual.keys() - expected.keys())}")
    for name in sorted(expected):
        old, new = expected[name], actual[name]
        if old != new:
            offset = next((i for i, (a, b) in enumerate(zip(old, new)) if a != b), min(len(old), len(new)))
            context = ""
            if name.endswith(".layout"):
                prefix = old[:offset].decode("utf-8")
                calls = [line.split("\t")[1] for line in prefix.splitlines() if line.startswith("layout-call\t")]
                paragraph = calls[-1] if calls else sum(line.startswith("paragraph\t") for line in prefix.splitlines())
                event = prefix.count("\n") + 1
                context = f", layout call {paragraph}, trace line {event}"
            raise ValueError(f"Section differs: {name}, first byte offset {offset}{context}, "
                             f"expected {len(old)} bytes, got {len(new)}")


ARCHIVES = {
    "bin": ("sections.tar.gz", "inventory.json"),
    "layout": ("layouts.tar.gz", "layouts.json"),
    "ops": ("ops.tar.gz", "ops.json"),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dump", type=Path, required=True)
    parser.add_argument("--goldens", type=Path, default=HERE / "goldens")
    parser.add_argument("--capture-baseline", action="store_true", help="Capture CURRENT C++ before porting; never use to fix a mismatch")
    parser.add_argument("--layout", action="store_true", help="Compare paragraph layout traces")
    parser.add_argument("--ops", action="store_true", help="Compare chapter operation traces")
    parser.add_argument("--all", action="store_true", help="Verify sections, layout and operations in one pass")
    args = parser.parse_args()
    if args.all and (args.layout or args.ops or args.capture_baseline):
        parser.error("--all is for verification of all three baselines only")
    if args.ops and args.layout:
        parser.error("Choose either --ops or --layout")
    kinds = ("bin", "layout", "ops") if args.all else ("ops" if args.ops else "layout" if args.layout else "bin",)
    if sys.byteorder != "little" or struct.calcsize("i") != 4:
        raise ValueError("The Section wire oracle requires a little-endian host with 32-bit int")
    if args.capture_baseline:
        archive_name = ARCHIVES[kinds[0]][0]
        subprocess.run(["git", "diff", "--exit-code", "HEAD", "--", "lib", "src", "rust"],
                       cwd=REPO, check=True, capture_output=True, text=True)
        if (args.goldens / archive_name).exists():
            raise ValueError("Refusing to overwrite an existing baseline; use a new --goldens directory")
    results = collect(args.dump.resolve(), kinds)
    fixtures = {path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                for path in sorted((REPO / "test/epubs").glob("*.epub"))}
    for kind, (sections, inventory) in results.items():
        archive, manifest = ARCHIVES[kind]
        try:
            check(args, archive, manifest, fixtures, sections, inventory, kind == "layout", kind == "ops")
        except (ValueError, OSError, tarfile.TarError) as error:
            raise ValueError(f"{archive}: {error}") from error


def check(args, archive_name, manifest_name, fixtures, sections, inventory, layout, ops):
    from v80 import upgrade
    archive = args.goldens / archive_name
    if args.capture_baseline:
        args.goldens.mkdir(parents=True, exist_ok=True)
        stored = {name: compact_layout(data) for name, data in sections.items()} if layout else sections
        write_archive(archive, stored)
        limit = 1_500_000 if ops else 600_000 if layout else 1_000_000
        if archive.stat().st_size >= limit:
            raise ValueError(f"Golden archive exceeds size limit: {archive.stat().st_size} bytes")
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
        manifest = {"baseline_revision": revision, "epubs": fixtures, "sections": inventory}
        if layout:
            manifest["trace_format"] = "sampled-v1"
        (args.goldens / manifest_name).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        print(f"Captured {len(sections)} sections, {sum(len(data) for data in sections.values())} raw bytes, "
              f"{archive.stat().st_size} gzip bytes")
    else:
        manifest = json.loads((args.goldens / manifest_name).read_text(encoding="utf-8"))
        if fixtures != manifest["epubs"]:
            raise ValueError("EPUB corpus changed; inspect fixture changes before capturing a new baseline")
        actual = ({name: compact_layout(data) for name, data in sections.items()}
                  if layout and manifest.get("trace_format") == "sampled-v1" else sections)
        expected = read_archive(archive)
        expected_inventory = manifest["sections"]
        if not layout and not ops:
            changed = read_archive(args.goldens / "sections-v73-changes.tar.gz")
            for entry in expected_inventory:
                name = entry["section"]
                data = expected[name]
                if data[0] != 68 or hashlib.sha256(data).hexdigest() != entry["sha256"]:
                    raise ValueError(f"Unexpected historical section: {name}")
                expected[name] = upgrade(changed.pop(name, bytes([73]) + data[1:]))
                entry["pages"] = struct.unpack_from("<H", expected[name], 23)[0]
                entry["bytes"] = len(expected[name])
                entry["sha256"] = hashlib.sha256(expected[name]).hexdigest()
            if changed:
                raise ValueError(f"Unknown v73 reference sections: {sorted(changed)}")
        if not ops:
            # 4b6fdece keeps headings whole. 522b4f0d glues closing punctuation.
            kind = "layouts" if layout else "sections"
            changed = read_archive(args.goldens / f"{kind}-v80-changes.tar.gz")
            if layout:
                rows = json.loads((args.goldens / "layouts-v80-changes.json").read_text())
                updates = {row["section"]: row for row in rows}
                if updates.keys() != changed.keys():
                    raise ValueError("Raw and sampled layout references disagree")
            for entry in expected_inventory:
                name = entry["section"]
                if name in changed:
                    data = expected[name] = changed.pop(name)
                    if layout:
                        entry.update(updates[name])
                    else:
                        entry["pages"] = struct.unpack_from("<H", data, 23)[0]
                        entry["bytes"] = len(data)
                        entry["sha256"] = hashlib.sha256(data).hexdigest()
            if changed:
                raise ValueError(f"Unknown v80 references: {sorted(changed)}")
        if ops:
            references = {name: (digest, int(pages)) for digest, pages, name in
                          (line.split() for line in (args.goldens / "ops-v73.sha256").read_text().splitlines())}
            for line in (args.goldens / "ops-v80-changes.sha256").read_text().splitlines():
                digest, pages, name = line.split()
                references[name] = digest, int(pages)
            if references.keys() != actual.keys() or expected.keys() != actual.keys():
                raise ValueError("Operation reference sections changed")
            actual_inventory = {entry["section"]: entry for entry in inventory}
            def nested_replies(lines):
                return [(lines[i - 1], line) for i, line in enumerate(lines) if line.startswith(b"Reply\t")]
            for entry in expected_inventory:
                name = entry["section"]
                data = expected[name]
                if len(data) != entry["bytes"] or hashlib.sha256(data).hexdigest() != entry["sha256"]:
                    raise ValueError("Operation baseline manifest changed")
                historical = filter_paragraph_ops(data).splitlines(keepends=True)
                current = filter_paragraph_ops(actual[name]).splitlines(keepends=True)
                if nested_replies(current) != nested_replies(historical):
                    raise ValueError(f"Nested platform replies changed: {name}")
                native = b"".join(line for line in current if not line.startswith(b"Reply\t"))
                digest, pages = references[name]
                if hashlib.sha256(native).hexdigest() != digest:
                    raise ValueError(f"Operation trace differs from v80: {name}")
                if actual_inventory[name]["pages"] != pages or actual_inventory[name]["spine"] != entry["spine"]:
                    raise ValueError(f"Operation inventory changed: {name}")
            print(f"PASS: {len(actual)} upstream operation traces and nested reply streams")
            return
        compare(expected, actual)
        if inventory != expected_inventory:
            raise ValueError("Section inventory changed")
        print(f"PASS: {len(sections)} {'operation traces' if ops else 'layout traces' if layout else 'complete sections'} are byte-identical")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        print(error.stdout or "", file=sys.stderr)
        print(error.stderr or "", file=sys.stderr)
        raise SystemExit(f"Section tool failed with exit status {error.returncode}")
    except ValueError as error:
        raise SystemExit(str(error))
