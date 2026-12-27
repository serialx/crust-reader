"""Small ordered linker and disassembly transcripts for the C3 RAM report."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import residency as ram  # noqa: E402


def model(*entries):
    return {pc: ram.Row(pc, 16, section, "framework", "test.a", "unit.o", name)
            for pc, section, name in entries}


class Reachability(unittest.TestCase):
    def test_only_interrupt_path_crosses_into_flash(self):
        code = model(
            (0x1000, ram.IRAM, "radio_isr"),
            (0x1010, ram.IRAM, "step"),
            (0x1020, ram.IRAM, "task_only"),
            (0x2000, ram.FLASH, "planted"),
            (0x2010, ram.FLASH, "task"),
        )
        transcript = [
            "1000: 2801 jal 1010 <step>",
            "1010: bfc5 j 1000 <radio_isr>",
            "1014: 00030067 jr 0(t1) # 2000 <planted>",
            "2010: 123000ef jal 1020 <task_only>",
        ]
        calls = list(ram.transfers(transcript))
        self.assertEqual(calls, [(0x1000, 0x1010), (0x1010, 0x1000),
                                 (0x1014, 0x2000), (0x2010, 0x1020)])
        status, _, parents, indirect, violations = ram.closure(code, calls)
        self.assertEqual(violations, [(0x1010, 0x1014, 0x2000)])
        self.assertEqual(list(parents.items()), [(0x1000, None), (0x1010, 0x1000), (0x2000, 0x1010)])
        self.assertEqual(indirect, [])
        self.assertEqual(list(status.values()), ["direct", "direct", "movable"])

    def test_indirect_interrupt_transfer_pins_even_unreferenced_candidates(self):
        code = model((0x1000, ram.IRAM, "_interrupt_handler"),
                     (0x1010, ram.IRAM, "callback"), (0x1020, ram.IRAM, "other"))
        calls = ram.transfers(["1000: 9782 jalr a5", "1002: 8082 ret", "1004: 8702 jr a4"])
        status, _, _, indirect, violations = ram.closure(code, calls)
        self.assertEqual(indirect, [(0x1000, 0x1000), (0x1000, 0x1004)])
        self.assertEqual(list(status.values()), ["direct", "unresolved", "unresolved"])
        self.assertEqual(violations, [])

    def test_cache_guard_caller_tail_and_task_indirect(self):
        code = model((0x1000, ram.IRAM, "writer"), (0x1010, ram.IRAM, "spi_flash_disable_cache"),
                     (0x1020, ram.IRAM, "flush"), (0x1030, ram.IRAM, "task"))
        calls = ram.transfers([
            "1000: 010000ef jal ra,1010 <spi_flash_disable_cache>",
            "1004: 000080e7 jalr 0(ra) # 40000358 <memcpy>",
            "1008: e199 bnez a1,1024 <flush+4>",
            "1030: 9782 jalr a5",
        ])
        status, roots, _, indirect, _ = ram.closure(code, calls)
        self.assertEqual(roots[0x1000], "cache guard caller")
        self.assertEqual(list(status.values()), ["direct", "direct", "direct", "movable"])
        self.assertEqual(indirect, [])

    def test_write_caller_and_flash_intermediate(self):
        code = model((0x1000, ram.IRAM, "esp_flash_write"), (0x1010, ram.IRAM, "finish"),
                     (0x2000, ram.FLASH, "partition"), (0x2010, ram.FLASH, "log"))
        calls = [(0x2002, 0x1000), (0x1004, 0x2010), (0x2014, 0x1010)]
        status, roots, _, _, violations = ram.closure(code, calls)
        self.assertEqual(roots[0x2000], "write/erase caller")
        self.assertEqual(violations, [(0x1000, 0x1004, 0x2010)])
        self.assertEqual(list(status.values()), ["direct", "via flash"])

    def test_roots(self):
        names = ["_vector_table", "timer_alarm_handler", "esp_sleep_start_safe", "panicHandler",
                 "esp_flash_erase_region", "gdma_hal_clear_intr", "freeink::X3BandTransfer::completed(void*)"]
        rows = model(*[(i * 16, ram.IRAM, name) for i, name in enumerate(names)])
        self.assertEqual([ram.root(r) for r in rows.values()],
                         ["vectors", "timer", "sleep", "panic", "flash", "DMA/SPI/GPIO", "DMA/SPI/GPIO"])


class Accounting(unittest.TestCase):
    def test_source_classification(self):
        paths = ["/sdk/lib/libheap.a(heap_caps.c.o)", ".pio/build/default/libabc/FreeInkDisplay/bus/EpdBus.cpp.o",
                 ".pio/build/default/src/main.cpp.o", ".pio/build/default/lib43d/hal/HalSystem.cpp.o",
                 "release/libxp_ffi.a(xp_ffi.o)", ".pio/build/default/libd58/NimBLE-Arduino/foo.c.o"]
        self.assertEqual([ram.classify(p) for p in paths], [
            ("framework", "libheap.a", "heap_caps.c.o"), ("SDK", "FreeInkDisplay", "bus/EpdBus.cpp.o"),
            ("C++", "", "main.cpp.o"), ("C++", "hal", "HalSystem.cpp.o"),
            ("Rust", "libxp_ffi.a", "xp_ffi.o"), ("framework", "NimBLE-Arduino", "foo.c.o"),
        ])

    def test_lto_preserves_object_and_requires_unique_source(self):
        rows = [ram.Row(i, 1, ram.IRAM, *ram.classify("/tmp/part.ltrans.o"), "local") for i in range(3)]
        raw = {0: (1, "event.lto_priv.2"), 1: (1, "state")}
        reference = [dict(section=ram.IRAM, linkage=name, owner=owner, archive="", obj=obj, inferred_from="")
                     for name, owner, obj in [("event", "SDK", "bus.o"), ("state", "SDK", "bus.o"),
                                              ("state", "C++", "main.o")]]
        mapped = ram.source_rows(rows, raw, reference)
        self.assertEqual([(r.owner, r.obj, r.inferred_from) for r in mapped], [
            ("SDK", "part.ltrans.o", "bus.o"), ("LTO", "part.ltrans.o", ""), ("LTO", "part.ltrans.o", ""),
        ])

    def test_shared_entry_and_fill(self):
        text = """Linker script and memory map
.iram0.text 0x1000 0x10
 .text 0x1000 0xc libgcc.a(save-restore.o)
 *fill* 0x100c 0x4
Cross Reference Table"""
        sized, _ = ram.symbols("1000 000c T entry\n1000 0008 T alias\n1004 0008 T suffix")
        section = ram.sections(text)[ram.IRAM]
        rows = ram.partition(ram.IRAM, section, sized, sorted(sized))
        self.assertEqual([(r.address, r.size, r.symbol) for r in rows],
                         [(0x1000, 12, "entry"), (0x100c, 4, "*fill*")])

    def test_merged_pool_and_gap(self):
        body = """ .rodata.str1.4
                0x1000 0x8 liba.a(a.o)
 .data 0x1000 0x4 libb.a(b.o)
 .rodata.str1.4 0x1004 0xc libc.a(c.o)
"""
        self.assertEqual(list(ram.inputs(body)), [(4096, 4, "libb.a(b.o)"), (4100, 12, "(merged strings)")])
        with self.assertRaisesRegex(ValueError, "incomplete"):
            list(ram.partition(".dram0.data", (4096, 17, body), {}, []))


if __name__ == "__main__":
    unittest.main()
