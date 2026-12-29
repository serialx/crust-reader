"""Small linked RV32 fixtures exercise the same binutils as a real comparison."""

from contextlib import redirect_stdout
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import board_sizes
import firmware_size as meter
import relink_rust
from link_map import checked_map, pair_map
with redirect_stdout(None):
    from git_branch import loaded_digest, seal_image


class SizeTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def run_meter(self, *args, status=0, error=None):
        result = subprocess.run([sys.executable, meter.__file__, *args], capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stderr)
        if error:
            self.assertIn(error, result.stderr)
        return result.stdout

    def build(self, label, distance=256, function=False, data=False, constant=1, check=False):
        prefix = meter.tool_prefix()
        assembly = f"""
        .text
        .globl caller
        .type caller,@function
caller: call target
        li a0,{constant}
        ret
        .size caller,.-caller
        .section .callee,"ax"
        .type target,@function
target: ret
        .size target,.-target
        """
        if function:
            assembly += """
            .text
            .type planted,@function
planted:    .rept 31
            c.nop
            .endr
            ret
            .size planted,.-planted
            .set alias,planted
            """
        if data:
            assembly += """
            .section .rodata,"a"
            .type table,@object
table:      .fill 44,1,77
            .size table,.-table
            """
        script = f"""
        SECTIONS {{
          .flash.text 0x42000020 : {{ *(.text) . = ALIGN(16); }}
          .iram0.text 0x{0x42000020 + distance:x} : {{ *(.callee) }}
          .flash.rodata : {{ *(.rodata) }}
          _heap_start = 0x3fc90000;
        }}
        """
        (self.root / "test.ld").write_text(script)
        subprocess.run([prefix + "as", "-march=rv32imc", "-mabi=ilp32", "-o", "test.o"],
                       input=assembly, text=True, check=True, cwd=self.root)
        subprocess.run([prefix + "ld", "-melf32lriscv", "-Ttest.ld", "-Map=" + label + ".map",
                        "test.o", "-o", label + ".elf"], cwd=self.root, check=True)
        subprocess.run([prefix + "objcopy", "-O", "binary", label + ".elf", label + ".bin"],
                       cwd=self.root, check=True)
        elf = self.root / (label + ".elf")
        binary = elf.with_suffix(".bin")
        # One ESP segment with an application descriptor and the linked bytes.
        image = bytearray(32 + 256) + binary.read_bytes()
        image[:2] = b"\xe9\x01"
        image[23] = 1
        struct.pack_into("<II", image, 24, 0x3C000020, len(image) - 32)
        image[32:36] = bytes.fromhex("3254cdab")
        if check:
            image[80:112] = b"crust-check".ljust(32, b"\0")
            with elf.open("rb") as stream:
                image[176:208] = loaded_digest(stream)
        else:
            image[176:208] = hashlib.sha256(elf.read_bytes()).digest()
        image.extend(bytes(16))
        binary.write_bytes(seal_image(image))
        return elf

    def test_check_pair_ignores_non_loaded_bytes(self):
        base = self.build("base", check=True)
        head = self.build("head", check=True)
        with head.open("ab") as stream:
            stream.write(b"debug-only change")
        report = json.loads(self.run_meter("compare", base, head, "--json"))
        self.assertEqual(report["raw"], 0)

    def test_changed_loaded_byte(self):
        elf = self.build("changed", check=True)
        text = meter.sections(meter.tool_prefix(), elf)[0][".flash.text"]
        data = bytearray(elf.read_bytes())
        data[text.offset] ^= 1
        elf.write_bytes(data)
        self.run_meter("compare", elf, elf, status=2, error="different ELF digest")

    def test_swapped_check_image(self):
        elf = self.build("base", check=True)
        other = self.build("other", check=True, constant=2)
        elf.with_suffix(".bin").write_bytes(other.with_suffix(".bin").read_bytes())
        self.run_meter("compare", elf, elf, status=2, error="different ELF digest")

    def test_ordinary_requires_whole_elf(self):
        elf = self.build("ordinary")
        self.run_meter("compare", elf, elf)
        with elf.open("ab") as stream:
            stream.write(b"debug-only change")
        self.run_meter("compare", elf, elf, status=2, error="different ELF digest")

    def test_corrupt_image_seal(self):
        for check in (False, True):
            with self.subTest(check=check):
                elf = self.build("bad-seal", check=check)
                binary = elf.with_suffix(".bin")
                image = bytearray(binary.read_bytes())
                image[288] ^= 1
                binary.write_bytes(image)
                self.run_meter("compare", elf, elf, status=2, error="invalid ESP image seal")

    def test_distance_alignment_and_combination(self):
        base = self.build("base")

        def change(**options):
            head = self.build("head", **options)
            return json.loads(self.run_meter("compare", base, head, "--json"))

        for distance, extra in [(4096, 2), (2**21, 6)]:
            neutral = change(distance=distance)
            self.assertEqual(neutral["source"], 0)
            self.assertEqual(neutral["position"], neutral["raw"])
            caller = next(r for r in neutral["changes"] if r["name"] == "caller")
            self.assertEqual(caller["position"], extra)
        a = change(function=True)
        b = change(data=True)
        combined = change(function=True, data=True, distance=2**21)
        self.assertEqual(a["source"], 64)
        self.assertEqual(b["source"], 44)
        self.assertEqual(combined["source"], a["source"] + b["source"])
        self.assertEqual(combined["source"] + combined["position"], combined["raw"])
        self.assertEqual(change(constant=2)["changes"][0]["name"], "caller")

    def test_owner_paths(self):
        self.assertEqual(meter.owner("xp_core::text::shape", "", ""), ("Rust", "xp_core::text"))
        self.assertEqual(meter.owner("<xp_ffi::app::home::Owner>::draw", "", ""),
                         ("Rust", "xp_ffi::app::home"))
        self.assertEqual(meter.owner("draw", "", ".pio/build/gh_release/lib2a4/FreeInkDisplay/p.cpp.o"),
                         ("SDK", "FreeInkDisplay"))
        self.assertEqual(meter.owner("xp_shape::shaper::apply_table::<Engine>", "", ""),
                         ("Rust", "xp_shape::shaper"))
        self.assertEqual(meter.owner("xp_export", "crates/xp-ffi/src/app/home.rs", ""),
                         ("Rust", "xp_ffi::app::home"))
        self.assertEqual(meter.owner("draw", "", ".pio/build/gh_release/src/Screen.cpp.o"),
                         ("C++", "Screen.cpp"))
        self.assertEqual(meter.owner("draw", "/src/freeink-sdk/a.cpp", "")[0], "SDK")
        self.assertEqual(meter.owner("run", "", "libfreertos.a(tasks.o)")[0], "Libraries")

    def test_added_call_is_source(self):
        before = meter.Symbol(calls={"one": [2]})
        after = meter.Symbol(calls={"one": [8], "two": [8]})
        self.assertEqual(meter.position_delta(before, after), 6)

    def test_mismatched_image(self):
        elf = self.build("wrong")
        elf.with_suffix(".bin").write_bytes(b"\xe9" + bytes(256))
        self.run_meter("compare", elf, elf, status=2)

    def test_map_follows_elf_through_cache_and_compiler_probes(self):
        elf = self.build("first")
        cache = self.root / "cache"
        original = checked_map(elf)
        pair_map(elf, cache, linked=True)
        other = self.build("second", function=True)
        path = elf.with_suffix(".map")
        for wrong in ("Linker script and memory map\n.text 0x0 0x4\n", checked_map(other),
                      original.replace("0x3fc90000", "0x3fc90004")):
            path.write_text(wrong)
            with self.assertRaisesRegex(ValueError, "does not match"):
                checked_map(elf)
            pair_map(elf, cache, linked=False)
            self.assertEqual(checked_map(elf), original)
        with self.assertRaisesRegex(ValueError, "no matching map"):
            pair_map(other, cache, linked=False)
        self.assertFalse(other.with_suffix(".map").exists())

    def test_missing_map(self):
        elf = self.build("missing")
        elf.with_suffix(".map").unlink()
        self.run_meter("compare", elf, elf, status=2)

    def test_budget(self):
        path = self.root / "firmware.bin"
        with path.open("wb") as image:
            image.truncate(meter.budget())
            self.run_meter("budget", path)
            image.truncate(meter.budget() + 1)
            self.run_meter("budget", path, status=1)
        path.write_text("budget, which is 123 bytes")
        self.assertEqual(meter.budget(path), 123)

    def test_relink_requires_build(self):
        with patch.object(relink_rust, "ROOT", self.root), self.assertRaisesRegex(SystemExit, "full pio"):
            relink_rust.main()


class BoardSizes(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.history = self.root / "sizes.tsv"
        self.limits = board_sizes.limits(board_sizes.DECISION)
        for profile in self.limits.keys() - {"x3-x4"}:
            folder = self.root / profile
            folder.mkdir()
            (folder / "firmware.bin").write_bytes(b"baseline")

    def command(self, action, *options, status=0):
        result = subprocess.run([sys.executable, board_sizes.__file__, action, self.root, *options],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result.stdout if status != 2 else result.stderr

    def step(self, number, status=0):
        return self.command("step", "--record", str(number), "--history", self.history, status=status)

    def test_missing_profile_prevents_record(self):
        (self.root / "onepage/firmware.bin").unlink()
        self.assertIn("onepage", self.step(63, status=2))
        self.assertFalse(self.history.exists())

    def test_repeated_step_checks_values_and_running_sum(self):
        self.step(63)
        path = self.root / "picco/firmware.bin"
        path.write_bytes(b"ten bytes!")
        original = self.step(64)
        before = self.history.read_bytes()
        self.assertEqual(self.step(64), original)
        path.write_bytes(b"short")
        self.assertIn("different sizes", self.step(64, status=2))
        self.assertEqual(self.history.read_bytes(), before)
        self.assertIn("picco\t10\t5\t-5\t-3\t299536\t299539", self.step(65))

    def test_release_at_and_over_ceiling(self):
        for name, _, ceiling in self.limits.values():
            with (self.root / name).open("wb") as image:
                image.truncate(ceiling)
        self.assertEqual(len(self.command("release").splitlines()), 11)
        with (self.root / name).open("ab") as image:
            image.write(b"x")
        self.assertIn(f"{name}\t{ceiling + 1}\t{ceiling}\t-1", self.command("release", status=1))

    def test_bad_table_row_is_not_skipped(self):
        table = self.root / "decision.md"
        table.write_text(board_sizes.DECISION.read_text().replace("5,463,376", "5,46x,376"))
        with self.assertRaisesRegex(ValueError, "budget row.*Sticky"):
            board_sizes.limits(table)


if __name__ == "__main__":
    unittest.main()
