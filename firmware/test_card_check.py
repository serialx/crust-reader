"""The no-write check examines the volume, leaving its MBR and capture alone."""
from pathlib import Path
from tempfile import TemporaryDirectory
import struct
import unittest

import card_check


class CardCheckTests(unittest.TestCase):
    def test_preserve_allocated_ranges_and_holes(self):
        with TemporaryDirectory() as tmp:
            src = Path(tmp) / "disk.img"
            dst = Path(tmp) / "volume.img"
            sector = bytearray(512)
            sector[450] = 0x0C
            sector[510:] = b"\x55\xaa"
            struct.pack_into("<II", sector, 454, 2, 1024)
            with src.open("wb") as f:
                f.write(sector)
                f.seek(1024)
                f.write(b"boot")
                f.seek(1025 * 512)
                f.write(b"last" * 128)
                f.write(b"after")
            original = src.read_bytes()
            card_check.extract(src, dst)
            self.assertEqual(src.read_bytes(), original)
            self.assertEqual(dst.read_bytes(), original[1024:1026 * 512])

    def test_bad_mbr_and_invalid_file_system_fail(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "disk.img"
            path.write_bytes(b"short")
            with self.assertRaises(ValueError):
                card_check.check(path)
            sector = bytearray(512)
            sector[450] = 0x0B
            sector[510:] = b"\x55\xaa"
            struct.pack_into("<II", sector, 454, 1, 10)
            path.write_bytes(sector)
            with self.assertRaises(ValueError):
                card_check.check(path)
            path.write_bytes(sector + bytes(5120))
            self.assertNotEqual(card_check.check(path).returncode, 0)
