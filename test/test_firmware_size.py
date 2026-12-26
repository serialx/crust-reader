"""Small linked RV32 fixtures exercise the same binutils as a real comparison."""

import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import firmware_size as meter
import relink_rust


class SizeTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def run_meter(self, *args, status=0):
        result = subprocess.run([sys.executable, meter.__file__, *args], capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result.stdout

    def build(self, label, distance=256, function=False, data=False, constant=1):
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
        return self.root / (label + ".elf")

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


if __name__ == "__main__":
    unittest.main()
