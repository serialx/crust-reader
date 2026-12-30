"""Exercise whole-card comparisons without a recording or a mounted card."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from card import PIECE, compare_images


class CardTest(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.work = Path(folder.name) / "work"
        self.final = Path(folder.name) / "final"

    def rejects(self, reason):
        with self.assertRaises(ValueError) as error:
            compare_images(self.work, self.final)
        self.assertEqual(str(error.exception), f"{self.work} and {self.final} differ {reason}")

    def test_sizes(self):
        for left, right in [(b"", b""), (b"abc", b"abc"), (b"", b"x"),
                            (b"abc", b"ab"), (b"abc", b"abcd")]:
            with self.subTest(left=left, right=right):
                self.work.write_bytes(left)
                self.final.write_bytes(right)
                if left == right:
                    compare_images(self.work, self.final)
                else:
                    self.rejects(f"in size: {len(left)} and {len(right)} bytes")

    def test_offsets(self):
        data = b"a" * (PIECE + 7)
        self.work.write_bytes(data)
        self.final.write_bytes(data)
        compare_images(self.work, self.final)
        for offset in [0, PIECE - 1, PIECE, PIECE + 1, len(data) - 1]:
            with self.subTest(offset=offset):
                self.final.write_bytes(data[:offset] + b"x" + data[offset + 1:])
                self.rejects(f"at offset {offset} (byte {offset + 1})")

        self.final.write_bytes(b"x" + data[1:-1] + b"x")
        self.rejects("at offset 0 (byte 1)")

    def test_unwritten(self):
        with self.work.open("wb") as image:
            image.truncate(8192)
        self.final.write_bytes(bytes(8192))
        compare_images(self.work, self.final)
        with self.final.open("r+b") as image:
            image.seek(4096)
            image.write(b"xx")
        self.rejects("at offset 4096 (byte 4097)")


if __name__ == "__main__":
    unittest.main()
