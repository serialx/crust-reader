"""Check diagnostics and byte coverage without building the reader."""

from contextlib import redirect_stdout
import hashlib
from io import StringIO
from pathlib import Path
import os
import runpy
import struct
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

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


class CheckImageTests(unittest.TestCase):
    """The post-link step of CRUST_CHECK_BUILD in scripts/git_branch.py."""

    def setUp(self):
        with redirect_stdout(StringIO()):
            self.module = runpy.run_path(str(Path(__file__).parents[1] / "scripts/git_branch.py"))

    def build(self, debug, text=b"\1\2\3\4"):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = bytearray(elf())
            code[52:56] = text
            # The name of the string table is not loaded, like debug data.
            names = code.index(b".shstrtab")
            code[names:names + 9] = debug
            (root / "firmware.elf").write_bytes(code)
            image = bytearray(application())
            image[32:36] = bytes.fromhex("3254cdab")
            image[176:208] = hashlib.sha256(code).digest()
            (root / "firmware.bin").write_bytes(self.module["seal_image"](image))
            actions = {}
            env = SimpleNamespace(subst=lambda _: str(root / "firmware.elf"),
                                  AddPostAction=lambda name, action: actions.update({name: action}))
            self.module["hash_loaded_elf"](env)
            action, = actions.values()
            action(None, [SimpleNamespace(get_abspath=lambda: str(root / "firmware.bin"))], env)
            result = (root / "firmware.bin").read_bytes()
        self.assertEqual(self.module["seal_image"](result), result)
        return result

    def test_debug_data_does_not_change_the_image(self):
        self.assertEqual(self.build(b"/checkout"), self.build(b"/other/ab"[:9]))

    def test_loaded_bytes_change_the_image(self):
        self.assertNotEqual(self.build(b"/checkout"), self.build(b"/checkout", b"\1\2\3\5"))

    def flags(self, **values):
        class Env(dict):
            appended = []

            def subst(self, value):
                return "/pk" if "PACKAGES" in value else value

            def Append(self, **items):
                self.appended += items.get("CCFLAGS", [])

            def AddPostAction(self, *_):
                pass

            def AddBuildMiddleware(self, *_):
                pass

        env = Env(PIOENV="default", PROJECT_DIR=str(Path(__file__).parents[1]), ENV={}, **values)
        env.appended = []
        with patch.dict(os.environ, CRUST_CHECK_BUILD="1"), redirect_stdout(StringIO()):
            self.module["inject_version"](env)
        return env.appended, env["ENV"]

    def test_framework_rebuild_gets_no_check_flags(self):
        flags, values = self.flags()
        self.assertIn("-ffile-prefix-map=/pk=/packages", flags)
        self.assertEqual(values, {"SOURCE_DATE_EPOCH": "0"})
        self.assertEqual(self.flags(CRUST_FRAMEWORK_REBUILD=False)[0], flags)
        self.assertEqual(self.flags(CRUST_FRAMEWORK_REBUILD=True), ([], {}))

    def test_checksum_and_digest_cover_the_image(self):
        image = bytearray(application())
        image[40] = 0x21
        sealed = self.module["seal_image"](image)
        self.assertEqual((len(sealed), sealed[-33]), (len(image), 0xEF ^ 0x21))
        self.assertEqual(sealed[-32:], hashlib.sha256(sealed[:-32]).digest())


if __name__ == "__main__":
    unittest.main()
