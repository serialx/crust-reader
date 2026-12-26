"""Check offline regeneration against the frozen inputs without downloading patterns."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from generate_hyphenation_trie import pack


class Generator(unittest.TestCase):
    def test_reproduce(self):
        sources = sorted((HERE / "frozen/data/hyph").glob("*.bin"))
        self.assertEqual(len(sources), 11)
        with tempfile.TemporaryDirectory() as directory:
            command = [sys.executable, str(ROOT / "scripts/generate_hyphenation_trie.py")]
            for source in sources:
                command.extend(["--input", source, "--output", Path(directory) / source.name])
            subprocess.run(command, check=True)
            for source in sources:
                expected = ROOT / "rust/crates/xp-layout/data/hyph" / source.name
                self.assertEqual((Path(directory) / source.name).read_bytes(), expected.read_bytes())

    def test_invalid(self):
        # Missing header, invalid root, truncated edge, cycle, duplicate label.
        root = (4).to_bytes(4, "big")
        for blob in (b"", bytes(5), root + b"\x01a", root + b"\x01a\0", root + b"\x02aa\0\0"):
            with self.subTest(blob=blob), self.assertRaises(ValueError):
                pack(blob)


if __name__ == "__main__":
    unittest.main()
