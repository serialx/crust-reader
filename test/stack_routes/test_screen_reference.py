"""Negative control for the unit-base inputs used by the default stack audit."""
import gzip
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import screen_stack


class ScreenReferenceTest(unittest.TestCase):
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
