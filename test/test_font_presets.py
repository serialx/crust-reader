"""Check the boundaries of the converter's CJK preset."""

from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "lib/EpdFont/scripts"))
from fontconvert_sdcard import resolve_intervals


class FontPresetsTest(unittest.TestCase):
    def test_enclosed_cjk_joins_katakana_and_compatibility(self):
        intervals = resolve_intervals("cjk")
        self.assertIn((0x31F0, 0x33FF), intervals)
        for neighbor in (0x31EF, 0x3400):
            self.assertFalse(any(start <= neighbor <= end for start, end in intervals))


if __name__ == "__main__":
    unittest.main()
