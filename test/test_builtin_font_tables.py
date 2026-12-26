"""Check shared built-in tables and the full-width fallback on the real font headers."""

from pathlib import Path
import re
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "lib/EpdFont/scripts"))
import share_builtin_tables as share


class BuiltinFontTablesTest(unittest.TestCase):
    def test_aliases_preserve_types_and_values(self):
        source = ROOT / "lib/EpdFont/builtinFonts"
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp)
            count = share.generate(source, out)
            self.assertGreater(count, 0)
            tables = dict((name, (kind, body)) for kind, name, body in re.findall(
                r"static const (\w+) (table_\w+)\[\] = \{\n(.*?)^\};",
                (out / "BuiltinFontTables.generated.h").read_text(), re.M | re.S))
            self.assertEqual(len(tables), count)
            for name in share.FACE_INCLUDE.findall((source / "all.h").read_text()):
                before, after = (source / name).read_text(), (out / name).read_text()
                for table in share.TABLE.finditer(before):
                    if table[0] in after:
                        continue
                    alias = re.search(r"auto& " + table[2] + r" = builtin_font_tables::(\w+);", after)
                    self.assertIsNotNone(alias, table[2])
                    kind, body = tables[alias[1]]
                    self.assertEqual(kind, table[1])
                    self.assertEqual(share.COMMENT.sub("", body).split(), share.COMMENT.sub("", table[3]).split())

    def test_overlapping_ink_keeps_distinct_starts_and_last_bound(self):
        ink = [b"", b"abc", b"abc", b"bcd", b"", b"cde"]
        pool, starts = share.overlap(ink)
        self.assertLess(len(pool), sum(map(len, ink)))
        self.assertEqual(starts[0], starts[1])
        self.assertEqual(starts[4], starts[5])
        self.assertEqual(len(set(starts)), 4, "merged starts")
        self.assertEqual(starts[-1] + len(ink[-1]), len(pool))
        for start, picture in zip(starts, ink):
            self.assertEqual(pool[start:start + len(picture)], picture)

    def test_face_that_exceeds_packed_fields_keeps_original_records(self):
        font = """static const uint8_t wideBitmaps[8] = {
    0,0,0,0,0,0,0,0,
};
static const EpdGlyph wideGlyphs[] = {
    { 8, 8, 128, -1, 8, 8, 0 },
};
static const EpdUnicodeInterval wideIntervals[] = {
    { 1, 1, 0 },
};
static const EpdFontData wide = {
    wideBitmaps, wideGlyphs, wideIntervals, 1, 8, 8, 0, false, nullptr, 0, nullptr,
};
"""
        def packed(original):
            faces = {"wide": original}
            share.pack_faces(ROOT, faces, None)
            return faces["wide"]

        self.assertIn("EpdBuiltinGlyph", packed(font))
        for old, new in [("-1, 8", "-129, 8"), ("-1, 8", "-1, 128"), ("128,", "1024,"),
                         ("8, 8, 128", "64, 1, 128")]:
            wide = font.replace(old, new)
            self.assertNotEqual(wide, font)
            self.assertEqual(packed(wide), wide)
        # A valid direct offset can exceed the compact plane's range.
        large = font.replace("Bitmaps[8]", "Bitmaps[65544]").replace(
            "0,0,0,0,0,0,0,0,", "0," * 65544).replace("8, 8, 0 }", "8, 8, 65536 }")
        self.assertEqual(packed(large), large)
        # Malformed data must never take the full-width escape.
        for old, new in [("8, 8, 0", "8, 8, 65536"), ("8, 8, 0", "8, 9, 0"),
                         ("1, 1, 0", "1, 1, 1"), ("128,", "65536,")]:
            with self.assertRaises(ValueError):
                packed(font.replace(old, new))

    def test_rejects_corrupt_groups_and_cached_streams(self):
        name = "notosans_14_regular.h"
        original = (ROOT / "lib/EpdFont/builtinFonts" / name).read_text()
        with tempfile.TemporaryDirectory() as temp:
            for field in ("1, 2696, 6661, 98, 0", "0, 2695, 6661, 98, 0",
                          "0, 2696, 6662, 98, 0", "0, 2696, 6661, 98, 1"):
                bad = original.replace("0, 2696, 6661, 98, 0", field)
                self.assertNotEqual(bad, original)
                with self.assertRaises((ValueError, share.zlib.error)):
                    share.pack_faces(ROOT, {name: bad}, Path(temp))
            share.pack_faces(ROOT, {name: original}, Path(temp))
            cache, = Path(temp).glob("*.streams")
            cache.write_bytes(cache.read_bytes()[:-1])
            with self.assertRaisesRegex(ValueError, "bad built-in stream cache"):
                share.pack_faces(ROOT, {name: original}, Path(temp))


if __name__ == "__main__":
    unittest.main()
