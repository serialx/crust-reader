import tempfile
import unittest
from pathlib import Path

import card_dates


class CardDateTests(unittest.TestCase):
    def test_fat_counts_both_entries_and_detects_each_field(self):
        entry = bytearray(32)
        entry[:11] = b"OLD     TXT"
        entry[11] = 32

        def raw(row):
            return next(card_dates.fat_entries([row]))[1]

        self.assertEqual(len(list(card_dates.fat_entries([entry, entry]))), 2)
        for i in range(13, 26):
            changed = entry.copy()
            changed[i] = 1
            self.assertEqual(raw(changed) == raw(entry), i in (20, 21))

    def test_exfat_includes_offsets_and_hundredths(self):
        primary, stream, name = (bytearray(32) for _ in range(3))
        primary[:2] = b"\x85\2"
        stream[0], stream[3] = 0xc0, 1
        name[0], name[2] = 0xc1, ord("A")
        primary[8:25] = range(17)
        item, = card_dates.exfat_entries(iter([primary, stream, name]))
        self.assertEqual(item, ("A", bytes(range(17)).hex(), None, 0))
        for bad in ([primary], [primary, stream]):
            with self.assertRaises(ValueError):
                list(card_dates.exfat_entries(iter(bad)))

    def test_short_image_is_not_an_empty_card(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "bad.img"
            path.write_bytes(b"\0" * 511)
            with self.assertRaises(ValueError):
                card_dates.dates(path)
