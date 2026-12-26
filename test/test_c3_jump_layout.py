"""C3 flash layout checks, including both ends of the JAL range."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from c3_jump_layout import JAL_REACH, REACH_SLACK, check_reach, function_sizes, sections_before_stubs


def link_map(start, end, jump, helper=None):
    return f"""Linker script and memory map
.iram0.text 0x40380000 0x10
 .text.native 0x40380000 0x10 libother.a(native.o)
.flash.text 0x42000020 0x320000
 .text.head
                {start:#x} 0x10 path/libxp_ffi.a(rust.o)
 .text.OUTLINED_FUNCTION_8
                {helper or jump:#x} 0x2 path/libxp_ffi.a(rust.o)
 .text.xp_call_memcpy
                {jump:#x} 0x8 path/libxp_ffi.a(rust.o)
                {jump:#x} xp_call_memcpy
 .text.end      {end - 16:#x} 0x10 path/libxp_ffi.a(rust.o)
 .text.other    0x42310000 0x10 path/libother.a(other.o)
.flash.rodata 0x3c000000 0x100
 .rodata.bytes 0x3c000000 0x100 path/libxp_ffi.a(rust.o)
"""


class JumpLayout(unittest.TestCase):
    def test_slack_at_both_ends(self):
        jump = 0x42100000
        start = jump - (JAL_REACH - 2 - REACH_SLACK)
        end = jump + (JAL_REACH - REACH_SLACK) + 2
        self.assertEqual(check_reach(link_map(start, end, jump)), REACH_SLACK)
        for bounds in [(start - 2, end), (start, end + 2)]:
            with self.assertRaisesRegex(ValueError, "JAL slack"):
                check_reach(link_map(*bounds, jump))

    def test_reserve_includes_the_start_of_the_shared_group(self):
        helper = 0x42100000
        jump = helper + 65536
        start = helper - 32768
        end = helper + JAL_REACH - REACH_SLACK + 2
        self.assertEqual(check_reach(link_map(start, end, jump, helper)), REACH_SLACK)
        with self.assertRaisesRegex(ValueError, "JAL slack"):
            check_reach(link_map(start, end + 2, jump, helper))
        with self.assertRaisesRegex(ValueError, "outlined"):
            check_reach(link_map(start, end, jump, helper).replace("OUTLINED_FUNCTION_", "other_"))

    def test_repeated_far_calls_only(self):
        sections = {".text.unlikely.cold": 8, ".text.side": 16, ".text.left": 700040,
                    ".text.OUTLINED_FUNCTION_79": 24, ".text.right": 700000, ".text.caller": 32}
        relocations = """RELOCATION RECORDS FOR [.text.caller]:
00000000 R_RISCV_CALL_PLT  cold
00000008 R_RISCV_CALL_PLT  cold
00000010 R_RISCV_CALL_PLT  side
00000018 R_RISCV_CALL_PLT  external
RELOCATION RECORDS FOR [.rodata]:
00000004 R_RISCV_CALL_PLT  side
RELOCATION RECORDS FOR [.text.left]:
00000010 R_RISCV_CALL_PLT  side
00000018 R_RISCV_CALL_PLT  side
"""
        order = list(sections_before_stubs(sections, relocations))
        self.assertEqual(order, [".text.side", ".text.left", ".text.OUTLINED_FUNCTION_79",
                                 ".text.unlikely.cold"])
        self.assertEqual(order, list(sections_before_stubs(sections, relocations)))

    def test_shared_budget_prefers_more_long_calls(self):
        # Only one of the two targets fits after preserving both reserves.
        sections = {".text.a": 64, ".text.b": 64, ".text.mid": 2 * (JAL_REACH - REACH_SLACK) - 320,
                    ".text.OUTLINED_FUNCTION_7": 32, ".text.caller": 64}
        relocations = "RELOCATION RECORDS FOR [.text.caller]:\n" + "".join(
            f"{i * 8:08x} R_RISCV_CALL_PLT  {name}\n" for i, name in enumerate("ababb"))
        self.assertEqual(list(sections_before_stubs(sections, relocations)),
                         [".text.a", ".text.mid", ".text.OUTLINED_FUNCTION_7", ".text.b"])

    def test_missing_stubs(self):
        with self.assertRaisesRegex(ValueError, "stubs"):
            check_reach(link_map(0x42010000, 0x42020000, 0x42018000).replace("xp_call_", "other_"))

    def test_all_outlined_helpers_follow_the_first_half(self):
        headers = """  0 .text.OUTLINED_FUNCTION_77 00000024 00000000
  1 .text.z 00000004 00000000
  2 .text.a 00000004 00000000
  3 .text.OUTLINED_FUNCTION_1 00000004 00000000
"""
        self.assertEqual(list(sections_before_stubs(function_sizes(headers))),
                         [".text.z", ".text.OUTLINED_FUNCTION_77", ".text.OUTLINED_FUNCTION_1"])

    def test_midpoint_by_size_preserves_order(self):
        headers = """  0 .text.z 00000004 00000000
  1 .rodata.foo 00000100 00000000
  2 .text.a 00000010 00000000
  3 .text.b 00000002 00000000
  4 .text.c 00000002 00000000
  5 .text.d 00000002 00000000
"""
        self.assertEqual(list(sections_before_stubs(function_sizes(headers))), [".text.z", ".text.a"])
        with self.assertRaisesRegex(ValueError, "function sections"):
            function_sizes("  0 .rodata.foo 00000010 00000000")


if __name__ == "__main__":
    unittest.main()
