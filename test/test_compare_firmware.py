"""Check diagnostics and byte coverage without building the reader."""

from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

from scripts.compare_firmware import compare


def application():
    # ESP image header, one segment with an app descriptor, checksum and digest.
    header = bytearray(24)
    header[0:2] = b"\xe9\x01"
    header[23] = 1
    return bytes(header) + struct.pack("<II", 0x3C000020, 256) + bytes(256 + 16 + 32)


def elf():
    # Minimal ELF32 with a four-byte .text, a string table and three section headers.
    ident = b"\x7fELF\x01\x01\x01"
    header = struct.pack("<16sHHIIIIIHHHHHH", ident, 2, 243, 1, 0, 0, 76, 0, 52, 0, 0, 40, 3, 2)
    names = b"\0.text\0.shstrtab\0"
    text = struct.pack("<10I", 1, 1, 6, 0, 52, 4, 0, 0, 4, 0)
    strings = struct.pack("<10I", 7, 3, 0, 0, 56, len(names), 0, 0, 1, 0)
    return header + bytes(4) + names.ljust(20, b"\0") + bytes(40) + text + strings


class CompareFirmwareTest(unittest.TestCase):
    def check_difference(self, data, changed, offset, section):
        with redirect_stdout(StringIO()) as output:
            self.assertEqual(compare(data, changed), 1)
        self.assertIn(section, output.getvalue())
        self.assertIn(f"(file {offset:#x})", output.getvalue())

    def test_no_ignored_bytes(self):
        # Sweep through every field and both sides of each boundary, including
        # the descriptor time/date, ELF hash, padding, checksum and digest.
        for data in (application(), elf()):
            for offset in range(len(data)):
                with self.subTest(size=len(data), offset=offset):
                    changed = bytearray(data)
                    changed[offset] ^= 1
                    self.check_difference(data, changed, offset, "1 differing byte")

    def test_sections_and_length(self):
        data = elf()
        self.check_difference(data, data[:52] + b"abcd" + data[56:], 52, ".text")
        self.check_difference(data, data[:-1], len(data) - 1, "section headers")
        data = application()
        self.check_difference(data, data + b"x", len(data), "trailing data")
        self.check_difference(data, data[:-1], len(data) - 1, "image SHA-256")

    def test_cli(self):
        tool = Path(__file__).resolve().parents[1] / "scripts/compare_firmware.py"
        with tempfile.TemporaryDirectory() as tmp:
            left, right = Path(tmp) / "a", Path(tmp) / "b"
            left.write_bytes(application())
            changed = bytearray(application())
            changed[176] ^= 1  # App descriptor's ELF hash
            changed[-1] ^= 1  # Image digest
            for data, code, messages in [
                (application(), 0, ["identical firmware"]),
                (changed, 1, ["segment 0 at", "file 0xb0", "image SHA-256", "file 0x14f"]),
            ]:
                right.write_bytes(data)
                result = subprocess.run([sys.executable, tool, left, right], capture_output=True, text=True)
                self.assertEqual(result.returncode, code, result.stderr)
                for message in messages:
                    self.assertIn(message, result.stdout)
            result = subprocess.run([sys.executable, tool, left, Path(tmp) / "missing"], capture_output=True)
            self.assertEqual(result.returncode, 2)

    def test_invalid_reference(self):
        for data in (b"", b"garbage", b"\x7fELF", application()[:-1]):
            with self.assertRaises(ValueError):
                compare(data, data)
