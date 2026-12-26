"""Share immutable built-in font tables and compact their glyph records."""

import argparse
from collections import defaultdict
import hashlib
from pathlib import Path
import re
import tempfile

# Match fontconvert.py's static arrays, not arbitrary C++ objects. Keep the
# declared element type and the entire normalized initializer in the key.
TABLE = re.compile(
    r"^static const (EpdUnicodeInterval|EpdLigaturePair|(?:u?int(?:8|16)_t)) "
    r"(\w+(?:Intervals|Kern(?:Left|Right)(?:Codepoints|ClassIds)|"
    r"KernRowOffsets|KernSparse(?:Cols|Values)|LigaturePairs))"
    r"\[\] = \{\n(.*?)^\};",
    re.MULTILINE | re.DOTALL,
)
FACE_INCLUDE = re.compile(r"^#include <builtinFonts/(\w+\.h)>$", re.MULTILINE)
COMMENT = re.compile(r"//[^\n]*|/\*.*?\*/", re.DOTALL)


GLYPHS = re.compile(r"^static const EpdGlyph (\w+Glyphs)\[\] = \{\n(.*?)^\};", re.M | re.S)
GLYPH_ROW = re.compile(r"\s*\{\s*(-?\d+(?:,\s*-?\d+){6})\s*\},\s*(?://[^\n]*)?")
DESCRIPTOR = re.compile(r"^(static (?:constexpr|const) EpdFontData \w+ = )\{\n(.*?)^\};", re.M | re.S)


BITMAPS = re.compile(r"^static const uint8_t (\w+Bitmaps)\[(\d+)\] = \{\n(.*?)^\};", re.M | re.S)


def overlap(pictures):
    """Join suffixes to prefixes. Distinct starts are cache keys, even for equal ink."""
    if not pictures or not pictures[-1]:
        raise ValueError("the last glyph must set the pool extent")
    # Each chain owns (bytes, original index -> offset within the chain).
    chains = {i: (p, {i: 0}) for i, p in enumerate(pictures) if p}
    last = len(pictures) - 1
    for width in range(max(map(len, pictures)) - 1, 0, -1):
        prefixes = defaultdict(list)
        for i, (data, _) in chains.items():
            if len(data) > width:
                prefixes[data[:width]].append(i)
        for i in list(chains):
            while i in chains:
                data, starts = chains[i]
                if len(data) <= width or last in starts:
                    break
                shift = len(data) - width
                options = prefixes[data[-width:]]
                occupied = set(starts.values())
                for j in reversed(options):
                    if j != i and occupied.isdisjoint(shift + x for x in chains[j][1].values()):
                        break
                else:
                    break
                options.remove(j)
                tail, more = chains.pop(j)
                starts.update((index, shift + x) for index, x in more.items())
                chains[i] = data + tail[width:], starts

    blob = bytearray()
    offsets = [0] * len(pictures)
    for data, starts in sorted(chains.values(), key=lambda item: last in item[1]):
        for i, x in starts.items():
            offsets[i] = len(blob) + x
        blob.extend(data)
    for i in reversed(range(last)):
        if not pictures[i]:
            offsets[i] = offsets[i + 1]
    return bytes(blob), offsets


def bitmap_array(symbol, blob):
    lines = ["    " + "".join(f"0x{b:02X}, " for b in blob[i:i+16]).rstrip()
             for i in range(0, len(blob), 16)]
    return f"static const uint8_t {symbol}[{len(blob)}] = {{\n" + "\n".join(lines) + "\n};"


def pool_direct(face, fields, records):
    bitmap = BITMAPS.search(face)
    if not bitmap or bitmap[1] != fields[0] or not records or not records[-1][-2]:
        return face
    blob = bytes(int(token, 0) for token in bitmap[3].split(",") if token.strip())
    end = 0
    pictures = []
    for *_, length, offset in records:
        if offset != end:
            return face  # Only the original contiguous format is eligible.
        end += length
        pictures.append(blob[offset:end])
    if end != len(blob) or end != int(bitmap[2]):
        raise ValueError(f"{fields[0]}: inconsistent bitmap extent")
    data, starts = overlap(pictures)
    if len(data) >= len(blob):
        return face
    if starts[-1] + len(pictures[-1]) != len(data) or max(starts) > 65535:
        raise ValueError(f"{fields[0]}: invalid pool bounds")
    # Preserve each empty alias and distinguish even identical nonempty ink.
    seen = set()
    for i, (row, start, picture) in enumerate(zip(records, starts, pictures)):
        if (data[start:start+len(picture)] != picture
                or (not picture and start != starts[i+1])
                or (picture and start in seen)):
            raise ValueError(f"{fields[0]}: invalid overlap at glyph {i}")
        if picture:
            seen.add(start)
        row[-1] = start
    return face.replace(bitmap[0], bitmap_array(bitmap[1], data))


def compact_glyphs(name, face):
    glyphs = GLYPHS.search(face)
    if not glyphs:
        return face
    descriptor = DESCRIPTOR.search(face)
    fields = [field.strip() for field in COMMENT.sub("", descriptor[2]).split(",")] if descriptor else []
    if len(fields) < 8 or fields[1] != glyphs[1] or fields[7] not in ("true", "false"):
        raise ValueError(f"{name}: unrecognized built-in font descriptor")
    per_byte = 4 if fields[7] == "true" else 8
    records = []
    for line in glyphs[2].splitlines():
        match = GLYPH_ROW.fullmatch(line)
        if not match:
            raise ValueError(f"{name}: invalid glyph record: {line}")
        w, h, advance, left, top, length, offset = map(int, match[1].split(","))
        if not (0 <= w <= 255 and 0 <= h <= 255 and 0 <= advance <= 65535
                and -128 <= left <= 127 and -128 <= top <= 127 and 0 <= offset <= 65535
                and length == (w * h + per_byte - 1) // per_byte):
            # Future larger faces can still use the original full-width representation.
            return face
        records.append([w, h, advance, left, top, length, offset])
    if per_byte == 8 and fields[8:10] == ["nullptr", "0"]:
        face = pool_direct(face, fields, records)
    rows = [f"    {{ {w}, {h}, {advance}, {left}, {top}, {offset} }},"
            for w, h, advance, left, top, _, offset in records]
    compact = f"static const EpdBuiltinGlyph {glyphs[1]}[] = {{\n" + "\n".join(rows) + "\n};"
    fields_text = descriptor[2].replace(glyphs[1] + ",", "nullptr,", 1)
    wrapped = f"{descriptor[1]}withBuiltinGlyphs({{\n{fields_text}}}, {glyphs[1]});"
    return face.replace(glyphs[0], compact).replace(descriptor[0], wrapped)


def write_changed(path, text):
    if not path.exists() or path.read_text(encoding="utf-8") != text:
        with tempfile.NamedTemporaryFile(
            mode="w", encoding="utf-8", dir=path.parent, delete=False
        ) as output:
            temp_path = Path(output.name)
            try:
                output.write(text)
                output.close()
                temp_path.replace(path)
            finally:
                temp_path.unlink(missing_ok=True)


def generate(source, output):
    """Generate a profile-local aggregate and return the number of shared tables."""
    manifest = (source / "all.h").read_text(encoding="utf-8")
    names = FACE_INCLUDE.findall(manifest)
    if not names:
        raise ValueError("no built-in font faces in all.h")
    faces = {name: (source / name).read_text(encoding="utf-8") for name in names}
    tables = {}
    keys = {}

    for name, face in faces.items():
        for match in TABLE.finditer(face):
            element_type, symbol, initializer = match.groups()
            normalized = re.sub(r"\s+", "", COMMENT.sub("", initializer))
            key = element_type, normalized
            keys[name, symbol] = key
            count, _ = tables.get(key, (0, initializer))
            tables[key] = count + 1, initializer

    shared = {}
    declarations = []
    for key, (count, initializer) in sorted(tables.items()):
        if count < 2:
            continue
        element_type, normalized = key
        digest = hashlib.sha256(f"{element_type}:{normalized}".encode()).hexdigest()
        symbol = f"table_{digest[:24]}"
        shared[key] = symbol
        declarations.append(f"static const {element_type} {symbol}[] = {{\n{initializer}}};\n")

    output.mkdir(parents=True, exist_ok=True)
    write_changed(
        output / "BuiltinFontTables.generated.h",
        "#pragma once\n#include <EpdFontData.h>\n\n"
        "namespace builtin_font_tables {\n\n"
        + "\n".join(declarations)
        + "\n}  // namespace builtin_font_tables\n",
    )
    for name, face in faces.items():
        def replace(match):
            symbol = match[2]
            shared_symbol = shared.get(keys[name, symbol])
            if shared_symbol is None:
                return match[0]
            return f"static constexpr auto& {symbol} = builtin_font_tables::{shared_symbol};"

        write_changed(output / name, compact_glyphs(name, TABLE.sub(replace, face)))

    manifest = FACE_INCLUDE.sub(r'#include "\1"', manifest)
    write_changed(
        output / "BuiltinFontsShared.generated.h",
        '#pragma once\n#include "BuiltinFontTables.generated.h"\n'
        + manifest.removeprefix("#pragma once\n"),
    )
    return len(shared)


try:
    Import("env")  # PlatformIO/SCons
except NameError:
    if __name__ == "__main__":
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("source", type=Path)
        parser.add_argument("output", type=Path)
        args = parser.parse_args()
        print(f"Shared {generate(args.source, args.output)} built-in font tables")
else:
    source = Path(env.subst("$PROJECT_DIR")) / "lib/EpdFont/builtinFonts"
    output = Path(env.subst("$BUILD_DIR")) / "builtin_fonts"
    generate(source, output)
    env.Append(CPPPATH=[str(output)], CPPDEFINES=["CROSSPOINT_PACKED_BUILTIN_FONTS"])
