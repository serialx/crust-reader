import sys
from corpus import FONTS, SOURCE

sys.path.insert(0, str(FONTS / "scripts"))
import share_builtin_tables as share


def generate(out, faces):
    share.generate(SOURCE, out, cache=out.parent / "production-model")
    boundary_header(out)
    (out/"faces.inc").write_text("".join(f"    &{name},\n" for name, *_ in faces))


def boundary_header(out):
    headers = ["static const uint8_t edgeBits[65537] = {};\n",
               "static const int8_t edgeBearings[][2] = {{-128,127}};\n"]
    for two in (False, True):
        divisor = 4 if two else 8
        for wide in (False, True):
            name = ("wide" if wide else "edge") + str(int(two))
            rows = []
            for i, w in enumerate([0, 1, 3, 4, 5, 63, 255 if wide else 62]):
                length = (w*3 + divisor - 1) // divisor
                fields = [65535, -129, 128] if wide else [1023, -128, 127]
                rows.append([w, 3, *fields, length, 65536 if wide and not i else i*200])
            lines = ["    { " + ", ".join(map(str, row)) + " }," for row in rows]
            original = (f"static const EpdGlyph {name}Glyphs[] = {{\n" + "\n".join(lines)
                        + "\n};\n" + f"static const EpdFontData {name} = {{\n"
                        + f"edgeBits, {name}Glyphs, nullptr, 0, 8, 8, 0, {str(two).lower()},\n"
                        + "};\n")
            assert share.records(name, original)[1] == rows
            if wide:
                headers.append(original)
            else:
                packed = share.emit(original, rows, {(-128, 127): 0}, [r[-1] for r in rows], None)
                headers.append(packed.replace("builtin_font_tables::bearings", "edgeBearings"))
    (out/"edges.inc").write_text("".join(headers))
