"""Negative control for the unit-base inputs used by the default stack audit."""
import gzip
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import screen_stack


class ScreenReferenceTest(unittest.TestCase):
    def test_aligned_offset_table_needs_matching_registers(self):
        block = ("0c: 3c5826b7 lui a3,0x3c582\n10: abcdef00 addi a3,a3,-204 # 3c581f34 <data>\n"
                 "14: 3c582737 lui a4,0x3c582\n18: abcdef00 addi a4,a4,-68 # 3c581fbc <length>\n"
                 "1c: 3c5827b7 lui a5,0x3c582\n20: 00078793 mv a5,a5\n")
        self.assertEqual(screen_stack.language_tables(block), [0x3c581f34, 0x3c581fbc, 0x3c582000])
        with self.assertRaises(AssertionError):
            screen_stack.language_tables(block.replace("mv a5,a5", "mv a5,a4"))

    def test_aligned_language_table(self):
        getter = """100: 3c5826b7 lui a3,0x3c582
104: 00068693 mv a3,a3
108: 3c582737 lui a4,0x3c582
10c: 08870713 addi a4,a4,136
110: 3c5837b7 lui a5,0x3c583
114: ffc78793 addi a5,a5,-4"""
        self.assertEqual(screen_stack.language_tables(getter), [0x3c582000, 0x3c582088, 0x3c582ffc])
        with self.assertRaises(AssertionError):
            screen_stack.language_tables(getter.replace("mv a3,a3", "mv a3,a4"))

    def test_modified_base_allowance_is_rejected(self):
        base = screen_stack.reference_totals()
        self.assertEqual(base["elf"], screen_stack.BASE)
        base["matched"]["legacy/crash"] += 16
        with tempfile.TemporaryDirectory() as directory:
            tampered = Path(directory) / "base.json.gz"
            tampered.write_bytes(gzip.compress(screen_stack.reference_bytes(base)))
            with patch.object(screen_stack, "PIN", tampered), self.assertRaisesRegex(ValueError, "pinned audit"):
                screen_stack.reference_totals()


if __name__ == "__main__":
    unittest.main()
