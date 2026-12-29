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


def linked_elf(*, text=b"code", bss=0x2000, size=8, entry=0x1000, flags=5, debug=b"dbg",
               symbol=1, padding=0, segment=b"tail", align=4):
    names = b"\0.text\0.bss\0.debug_info\0.symtab\0.shstrtab\0"
    offset = 84 + padding
    payload = text + segment + debug + struct.pack("<IIIBBH", 0, symbol, 0, 0, 0, 0) + names
    header = struct.pack("<16sHHIIIIIHHHHHH", b"\x7fELF\x01\x01\x01", 2, 243, 1, entry, 52,
                         offset + len(payload), 0, 52, 32, 1, 40, 6, 5)
    load = struct.pack("<8I", 1, offset, 0x1000, 0x1000, 8, 8, flags, 4)

    def section(name, kind, attrs, address, start, length, alignment=1, link=0, stride=0):
        return struct.pack("<10I", names.index(name), kind, attrs, address, start, length,
                           link, 0, alignment, stride)

    return (header + load + bytes(padding) + payload + bytes(40)
            + section(b".text", 1, 6, 0x1000, offset, 4, align)
            + section(b".bss", 8, 3, bss, offset + 8, size, 4)
            + section(b".debug_info", 1, 0, 0, offset + 8, len(debug))
            + section(b".symtab", 2, 0, 0, offset + 8 + len(debug), 16, 4, 5, 16)
            + section(b".shstrtab", 3, 0, 0, offset + 24 + len(debug), len(names)))


class LoadedImageTests(unittest.TestCase):
    def compare(self, data, expected):
        tool = Path(__file__).resolve().parents[1] / "scripts/compare_firmware.py"
        with tempfile.TemporaryDirectory() as tmp:
            left, right = Path(tmp) / "a", Path(tmp) / "b"
            left.write_bytes(linked_elf())
            if data is not None:
                right.write_bytes(data)
            result = subprocess.run([sys.executable, tool, "--loaded", left, right], capture_output=True, text=True)
            self.assertEqual(result.returncode, expected, result.stderr)
            self.assertNotIn("Traceback", result.stderr)
            return result.stdout.splitlines()

    def test_own_offsets_and_nonloaded_differences(self):
        lines = self.compare(linked_elf(padding=12, debug=b"longer", symbol=2), 0)
        self.assertEqual(lines, ["identical loaded image", "outside loaded image: .debug_info, .symtab"])
        self.assertEqual(self.compare(linked_elf(padding=8), 0),
                         ["identical loaded image", "outside loaded image: none"])

    def test_loaded_differences(self):
        for changes, labels in [
            (dict(text=b"Code"), [".text", "PT_LOAD 0"]),
            (dict(align=8), [".text"]), (dict(bss=0x3000), [".bss"]), (dict(size=16), [".bss"]),
            (dict(entry=0x1004), ["entry point"]), (dict(flags=4), ["PT_LOAD 0"]),
            (dict(segment=b"Tail"), ["PT_LOAD 0"]),
        ]:
            with self.subTest(changes=changes):
                lines = self.compare(linked_elf(**changes), 1)
                self.assertEqual([line.split(":")[0] for line in lines], labels)

    def test_invalid_loaded_input(self):
        for data in (application(), None, b"\x7fELF", linked_elf()[:-1]):
            with self.subTest(data=data):
                self.compare(data, 2)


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

            class Env(dict):
                pass

            env = Env()
            env.subst = lambda _: str(root / "firmware.elf")
            env.AddPostAction = lambda name, action: actions.update({name: action})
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

    def test_guard_traces_only_a_matching_check_image(self):
        with patch.object(sys, "path", [str(Path(__file__).parent / "ui_screens"), *sys.path]):
            from guard_pair import trace_build

        seal = self.module["seal_image"]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            binary = root / "firmware.bin"
            linked = root / "firmware.elf"
            linked.write_bytes(elf())
            for name in ("bootloader.bin", "partitions.bin"):
                (root / name).write_text(name)

            image = bytearray(self.build(b".shstrtab", bytes(4)))
            image[80:112] = b"crust-check".ljust(32, b"\0")
            original = seal(image)
            binary.write_bytes(original)
            with trace_build(root) as staged:
                self.assertNotEqual(staged, root)
                image[176:208] = hashlib.sha256(elf()).digest()
                self.assertEqual((staged / "firmware.bin").read_bytes(), seal(image))
                for name in ("firmware.elf", "bootloader.bin", "partitions.bin"):
                    self.assertTrue((staged / name).samefile(root / name))
            self.assertFalse(staged.exists())
            self.assertEqual(binary.read_bytes(), original)

            linked.write_bytes(elf()[:52] + b"oops" + elf()[56:])
            with self.assertRaisesRegex(ValueError, "loaded sections"), trace_build(root):
                self.fail("accepted a different ELF")
            linked.write_bytes(elf())
            binary.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
            with self.assertRaisesRegex(ValueError, "Invalid check image"), trace_build(root):
                self.fail("accepted a damaged image")

            image[80:112] = b"ordinary".ljust(32, b"\0")
            binary.write_bytes(seal(image))
            with trace_build(root) as ordinary:
                self.assertEqual(ordinary, root)

    def flags(self, profile="default", check="1", **values):
        class Env(dict):
            appended = []

            def subst(self, value):
                return "/pk" if "PACKAGES" in value else value

            def Append(self, **items):
                self.appended += items.get("CCFLAGS", [])

            def AddPostAction(self, target, _):
                self.actions.append(target)

            def AddBuildMiddleware(self, *_):
                pass

            def GetProjectOption(self, name, default):
                return ["-DCROSSPOINT_VERSION=\\\"fixture\\\""]

        env = Env(PIOENV=profile, PROJECT_DIR=str(Path(__file__).parents[1]), ENV={}, **values)
        env.appended, env.actions = [], []
        with patch.dict(os.environ, CRUST_CHECK_BUILD=check), redirect_stdout(StringIO()):
            self.module["inject_version"](env)
        self.actions = env.actions
        self.deferred = env.get("CRUST_CHECK_ACTIONS", {})
        return env.appended, env["ENV"]

    def test_default_check_stamps_before_platform_actions_cold_and_warm(self):
        self.flags()
        self.assertEqual(self.actions, [])
        self.assertEqual([action.__name__ for action in self.deferred.values()], ["replace", "stamp"])
        for warm in (False, True):
            executors = {target: SimpleNamespace(post_actions=["platform"] if warm else [])
                         for target in self.deferred}
            dependencies = []

            class Env(dict):
                def File(self, target):
                    return SimpleNamespace(get_executor=lambda: executors[target])

                def Action(self, action):
                    return action.__name__

                def Depends(self, target, library):
                    dependencies.append((target, library))

            env = Env(CRUST_CHECK_ACTIONS=self.deferred, CRUST_CHECK_ARCHIVE="libxp_ffi.a")
            runpy.run_path(str(Path(__file__).parents[1] / "scripts/check_image_actions.py"),
                           init_globals={"Import": lambda _: None, "env": env})
            for target, action in self.deferred.items():
                actions = executors[target].post_actions
                if not warm:
                    actions.append("platform")
                self.assertEqual(actions, [action.__name__, "platform"])
            self.assertEqual(dependencies, [("$BUILD_DIR/${PROGNAME}.elf", "libxp_ffi.a")])

    def test_framework_rebuild_gets_no_check_flags(self):
        flags, values = self.flags()
        self.assertIn("-ffile-prefix-map=/pk=/packages", flags)
        self.assertEqual(values, {"SOURCE_DATE_EPOCH": "0"})
        self.assertEqual(self.flags(CRUST_FRAMEWORK_REBUILD=False)[0], flags)
        self.assertEqual(self.flags(CRUST_FRAMEWORK_REBUILD=True), ([], {}))

    def test_screen_image_can_be_a_check_build(self):
        expected = self.flags()
        self.assertEqual(self.flags("ui_oracle"), expected)
        self.assertEqual(self.actions, ["$BUILD_DIR/${PROGNAME}.bin", "$BUILD_DIR/${PROGNAME}.elf"])
        for profile, check in (("ui_oracle", "0"), ("gh_release", "1"), ("sticky", "1")):
            self.assertEqual(self.flags(profile, check), ([], {}), profile)
            self.assertEqual(self.actions, ["$BUILD_DIR/${PROGNAME}.elf"])
        # The Rust paths are trimmed for the same profiles.
        rust = (Path(__file__).parents[1] / "scripts/build_rust.py").read_text()
        self.assertIn('env["PIOENV"] in ("default", "ui_oracle") and os.environ.get("CRUST_CHECK_BUILD")', rust)

    def test_checksum_and_digest_cover_the_image(self):
        image = bytearray(application())
        image[40] = 0x21
        sealed = self.module["seal_image"](image)
        self.assertEqual((len(sealed), sealed[-33]), (len(image), 0xEF ^ 0x21))
        self.assertEqual(sealed[-32:], hashlib.sha256(sealed[:-32]).digest())


if __name__ == "__main__":
    unittest.main()
