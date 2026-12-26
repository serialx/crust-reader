import sys
from corpus import FONTS, SOURCE

sys.path.insert(0, str(FONTS / "scripts"))
import share_builtin_tables as share


def generate(out, faces):
    share.generate(SOURCE, out)
    boundary_header(out)
    (out/"faces.inc").write_text("".join(f"    &{name},\n" for name, *_ in faces))


def boundary_header(out):
    # The two depths use the same widths. Only the depth changes the rounding.
    headers = []
    for two in (False, True):
        name = "edge" + str(int(two))
        divisor = 4 if two else 8
        lines = []
        for i, w in enumerate([0, 1, 3, 4, 5, 63, 255]):
            length = (w*3 + divisor - 1) // divisor
            lines.append(f"    {{ {w}, 3, 65535, -128, 127, {length}, {i*200} }},")
        original = (f"static const EpdGlyph {name}Glyphs[] = {{\n" + "\n".join(lines)
                    + "\n};\n" + f"static const EpdFontData {name} = {{\n"
                    + f"edgeBits, {name}Glyphs, nullptr, 0, 8, 8, 0, {str(two).lower()},\n"
                    + "};\n")
        headers.append(share.compact_glyphs(name, original))
        for change in ("-129, 127", "-128, 128"):
            bad = original.replace("-128, 127", change, 1)
            assert share.compact_glyphs(name, bad) == bad, "bearing overflow"
        for bad in (original.replace("0, 3, 65535", "0, 3, 65536", 1),
                    original.replace("127, 0, 0", "127, 1, 0", 1),
                    original.replace("127, 0, 0", "127, 0, 65536", 1)):
            assert bad != original and share.compact_glyphs(name, bad) == bad, "overflow or invalid length"
        # Exercise the actual full-width C++ reader with representable wide fields.
        wide = original.replace(name, "wide" + str(int(two))).replace("-128, 127", "-129, 128")
        wide = wide.replace("128, 0, 0", "128, 0, 65536")
        headers.append(share.compact_glyphs(name, wide))
    (out/"edges.inc").write_text("static const uint8_t edgeBits[65537] = {};\n" + "".join(headers))
