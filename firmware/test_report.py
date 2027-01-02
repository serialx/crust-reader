import unittest

from report import marks, memory


class ReportTests(unittest.TestCase):
    def test_home_and_deepest_stacks(self):
        log = ("heap free=1 largest=1\n[FBF] Home bands=14\nheap free=4522 largest=4001\n"
               "stack unused io=4000 application=1400 render=1100\nEntering activity: Files\n"
               "heap free=1500 largest=1024\nstack unused io=3400 application=1800 render=890")
        result = marks(log)
        self.assertEqual((result["home_free"], result["home_largest"]), (4522, 4001))
        self.assertEqual(result["stack_unused"], dict(io=3400, application=1400, render=890))

    def test_product_has_no_serial_stack_marks(self):
        log = "[FBF] Home bands=35\n[MEM] Free: 129 bytes, Min Free: 120 bytes, MaxAlloc: 96 bytes"
        self.assertEqual(marks(log), dict(home_free=129, home_largest=96, stack_unused=None))

    def test_incomplete_or_mixed_session(self):
        for sample in ["", "heap free=40 largest=41", "Entering activity: Files\nheap free=41 largest=39",
                       "heap free=41 largest=39\nrst:0x3"]:
            with self.assertRaises(ValueError):
                marks("[FBF] Home bands=35\n" + sample)
        with self.assertRaises(ValueError):
            marks("heap free=41 largest=39")

    def test_alias_and_unified_instruction_memory(self):
        sections = {".data": 20, ".data.wifi": 8, ".bss": 50, ".noinit": 4, ".rwtext": 31,
                    ".stack": 65536, ".heap": 1024}
        c61 = memory("EM_RISCV", 32, sections)
        self.assertEqual(c61, dict(static_ram=82, instruction_ram=31, executor_stack=65536, heap_region=1024))
        extra = {".rwtext.wifi": 11, ".rwtext.checked": 5, ".trap": 4,
                 ".boot_memo": 24, ".dram2_uninit": 65536}
        actual = memory("EM_RISCV", 32, sections | extra)
        self.assertEqual(actual, c61 | dict(instruction_ram=51, static_ram=106, reclaimed_heap=65536))
        for machine in ("EM_RISCV", "EM_XTENSA"):
            alias = memory(machine, 32, sections | {".rwdata_dummy": 128})
            self.assertEqual(alias, c61 | dict(instruction_ram=128))
        for machine, bits, data in [("EM_ARM", 32, sections), ("EM_RISCV", 64, sections), ("EM_XTENSA", 32, {})]:
            with self.assertRaises(ValueError):
                memory(machine, bits, data)
