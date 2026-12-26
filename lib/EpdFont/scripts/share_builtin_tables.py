"""Share immutable built-in font tables and compact their glyph records."""

import argparse
from collections import defaultdict
import hashlib
from pathlib import Path
import re
import tempfile
import subprocess
import zlib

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


def records(name, face):
    glyphs = GLYPHS.search(face)
    descriptor = DESCRIPTOR.search(face)
    fields = [field.strip() for field in COMMENT.sub("", descriptor[2]).split(",")] if descriptor else []
    if not glyphs or len(fields) < 8 or fields[1] != glyphs[1] or fields[7] not in ("true", "false"):
        raise ValueError(f"{name}: unrecognized built-in font descriptor")
    per_byte = 4 if fields[7] == "true" else 8
    rows = []
    for line in glyphs[2].splitlines():
        match = GLYPH_ROW.fullmatch(line)
        if not match:
            raise ValueError(f"{name}: invalid glyph record: {line}")
        row = list(map(int, match[1].split(",")))
        w, h, advance, left, top, length, offset = row
        if not (0 <= w <= 255 and 0 <= h <= 255 and 0 <= advance <= 65535
                and -32768 <= left <= 32767 and -32768 <= top <= 32767 and 0 <= offset <= 0xffffffff
                and length == (w * h + per_byte - 1) // per_byte):
            raise ValueError(f"{name}: invalid dimensions, metric or length")
        rows.append(row)
    if not rows:
        raise ValueError(f"{name}: empty glyph array")
    return fields, rows


def numeric_rows(face, kind, symbol, count, columns):
    pattern = rf"^static const {kind} {symbol}\[\] = \{{\n(.*?)^\}};"
    table = re.search(pattern, face, re.M | re.S)
    if not table:
        raise ValueError(f"{symbol}: missing table")
    rows = []
    for line in COMMENT.sub("", table[1]).splitlines():
        match = re.fullmatch(r"\s*\{([^{}]+)\},\s*", line)
        if not match:
            raise ValueError(f"{symbol}: bad row")
        values = [int(token, 0) for token in match[1].split(",")]
        if len(values) != columns:
            raise ValueError(f"{symbol}: bad field count")
        rows.append(values)
    if len(rows) != int(count):
        raise ValueError(f"{symbol}: bad row count")
    return rows


def validate(name, face, fields, rows):
    spans = numeric_rows(face, "EpdUnicodeInterval", fields[2], fields[3], 3)
    end, last = 0, -1
    for start, stop, offset in spans:
        if not (last < start <= stop <= 0x10ffff and offset == end):
            raise ValueError(f"{name}: unordered or invalid interval")
        last, end = stop, end + stop - start + 1
    if end != len(rows):
        raise ValueError(f"{name}: wrong glyph count")
    bitmap = BITMAPS.search(face)
    if not bitmap or bitmap[1] != fields[0]:
        raise ValueError(f"{name}: missing bitmap")
    blob = bytes(int(token, 0) for token in bitmap[3].split(",") if token.strip())
    if len(blob) != int(bitmap[2]):
        raise ValueError(f"{name}: wrong byte count")
    if len(fields) < 11 or fields[10] != "nullptr":
        raise ValueError(f"{name}: unrecognized group map")
    if fields[8] == "nullptr":
        if int(fields[9]) or any(off+n > len(blob) for *_, n, off in rows) or sum(rows[-1][-2:]) != len(blob):
            raise ValueError(f"{name}: bitmap extent")
        return None
    if fields[7] != "true":
        raise ValueError(f"{name}: unsupported compressed table")
    groups = numeric_rows(face, "EpdFontGroup", fields[8], fields[9], 5)
    data = bytearray()
    byte = glyph = 0
    for off, size, unpacked, count, first in groups:
        if first != glyph or off != byte or count <= 0 or size <= 0 or first + count > len(rows):
            raise ValueError(f"{name}: invalid group")
        decoder = zlib.decompressobj(-15)
        block = decoder.decompress(blob[off:off+size])
        if not decoder.eof or decoder.unused_data or len(block) != unpacked:
            raise ValueError(f"{name}: bad group extent")
        pos = logical = 0
        for w, h, _, _, _, length, offset in rows[first:first+count]:
            if offset != logical:
                raise ValueError(f"{name}: wrong glyph offset")
            data.extend((w, h))
            stride = (w+3)//4
            bits = 0
            for _ in range(h):
                value = int.from_bytes(block[pos:pos+stride], "big")
                bits = (bits << (2*w)) | (value >> (stride*8 - 2*w))
                pos += stride
            data.extend((bits << (length*8 - 2*w*h)).to_bytes(length, "big"))
            logical += length
        if pos != unpacked:
            raise ValueError(f"{name}: wrong row extent")
        byte += size
        glyph += count
    if byte != len(blob) or glyph != len(rows):
        raise ValueError(f"{name}: incomplete groups")
    return data


def train(root, output, data):
    output.mkdir(parents=True, exist_ok=True)
    source = root / "lib/EpdFont/scripts/train.rs"
    key = hashlib.sha256(source.read_bytes() + data).hexdigest()
    path = output / (key + ".streams")
    if path.exists():
        checksum, result = path.read_bytes().split(b"\n", 1)
        if checksum != hashlib.sha256(result).hexdigest().encode():
            raise ValueError("bad built-in stream cache, remove " + str(path))
        return result
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        exe = Path(tmp) / "train"
        subprocess.run(["rustc", "--edition=2021", "-O", source, "-o", exe],
                       check=True, cwd=root / "rust")
        result = subprocess.check_output([exe], input=data)
        entry = Path(tmp) / "streams"
        entry.write_bytes(hashlib.sha256(result).hexdigest().encode() + b"\n" + result)
        entry.replace(path)
    return result


def pack_faces(root, faces, output):
    direct, grouped = {}, {}
    pairs = set()
    inputs = bytearray()
    for name, face in faces.items():
        fields, rows = records(name, face)
        data = validate(name, face, fields, rows)
        # The original full-width arrays remain valid for future larger faces.
        if any(w >= 64 or h >= 64 or a >= 1024 or min(x, y) < -128 or max(x, y) > 127
               or off > 65535 for w, h, a, x, y, _, off in rows):
            continue
        bearings = {(row[3], row[4]) for row in rows}
        if len(pairs | bearings) > 1024:
            continue
        pairs.update(bearings)
        if data is None:
            direct[name] = rows
        else:
            grouped[name] = rows
            inputs.extend(data)
    if not pairs:
        return ""
    table = {xy: i for i, xy in enumerate(sorted(pairs))}
    declarations = "static const int8_t bearings[][2] = {\n" + "".join(
        f"    {{ {x}, {y} }},\n" for x, y in table) + "};\n"
    for name, rows in direct.items():
        fields, _ = records(name, faces[name])
        face = pool_direct(faces[name], fields, rows)
        faces[name] = emit(face, rows, table, [row[-1] for row in rows], None)
    if grouped:
        encoded = train(root, output, inputs)
        pos = 6912
        if len(encoded) < pos or 0 in encoded[:pos]:
            raise ValueError("invalid model")
        declarations += bitmap_array("model", encoded[:pos]) + "\n"
        for name, rows in grouped.items():
            anchors, lengths, payload = [], bytearray(), bytearray()
            for i in range(len(rows)):
                if i % 16 == 0:
                    anchors.append(len(payload))
                length = encoded[pos]
                lengths.append(length)
                pos += 1
                payload.extend(encoded[pos:pos+length])
                pos += length
            if len(payload) != sum(lengths) or not 0 < len(payload) <= 65535:
                raise ValueError(f"{name}: invalid stream extent")
            face = faces[name]
            bitmap = BITMAPS.search(face)
            face = face.replace(bitmap[0], bitmap_array(bitmap[1], payload))
            faces[name] = emit(face, rows, table, anchors, lengths)
        if pos != len(encoded):
            raise ValueError("unexpected stream tail")
    return declarations


def emit(face, rows, table, offsets, lengths):
    glyphs = GLYPHS.search(face)
    descriptor = DESCRIPTOR.search(face)
    symbol = glyphs[1]
    # Record identity is the address of a word. Compact faces have no group
    # mapping, so the optional map pointer can refer to the extra planes.
    words = [w | h << 6 | advance << 12 | table[x, y] << 22
             for w, h, advance, x, y, _, _ in rows]
    start = f"static const EpdBuiltinGlyph {symbol}[] = {{\n"
    start += "".join(f"    0x{word:08X},\n" for word in words) + "};\n"
    start += f"static const uint16_t {symbol}Offsets[] = {{\n"
    start += "".join(f"    {value},\n" for value in offsets) + "};\n"
    streams = "nullptr, nullptr, 0"
    if lengths is not None:
        start += bitmap_array(symbol + "Lengths", lengths) + "\n"
        streams = f"{symbol}Lengths, builtin_font_tables::model, {sum(lengths)}"
    start += (f"static const EpdBuiltinPlanes {symbol}Planes = {{ "
              f"builtin_font_tables::bearings, {symbol}Offsets, {streams} }};")
    fields = descriptor[2].replace(symbol + ",", "nullptr,", 1)
    wrapped = f"{descriptor[1]}withBuiltinGlyphs({{\n{fields}}}, {symbol}, &{symbol}Planes);"
    return face.replace(glyphs[0], start).replace(descriptor[0], wrapped)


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


def generate(source, output, root=None, *, cache=None):
    """Generate a profile-local aggregate and return the number of shared tables."""
    manifest = (source / "all.h").read_text(encoding="utf-8")
    names = FACE_INCLUDE.findall(manifest)
    if not names:
        raise ValueError("no built-in font faces in all.h")
    faces = {name: (source / name).read_text(encoding="utf-8") for name in names}
    output.mkdir(parents=True, exist_ok=True)
    declarations = [pack_faces(root or Path(__file__).resolve().parents[3], faces, cache or output)]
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
    for key, (count, initializer) in sorted(tables.items()):
        if count < 2:
            continue
        element_type, normalized = key
        digest = hashlib.sha256(f"{element_type}:{normalized}".encode()).hexdigest()
        symbol = f"table_{digest[:24]}"
        shared[key] = symbol
        declarations.append(f"static const {element_type} {symbol}[] = {{\n{initializer}}};\n")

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

        write_changed(output / name, TABLE.sub(replace, face))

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
    generate(source, output, Path(env.subst("$PROJECT_DIR")))
    env.Append(CPPPATH=[str(output)], CPPDEFINES=["CROSSPOINT_PACKED_BUILTIN_FONTS"])
