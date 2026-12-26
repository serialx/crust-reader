"""Negative control for the unit-base inputs used by the default stack audit."""
import gzip
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import screen_stack
import settings_theme


class ScreenReferenceTest(unittest.TestCase):
    def test_aligned_theme_store(self):
        block = ("42087bde: fe478793 addi a5,a5,-28 # 3c370fe4 <vtable for BaseTheme+0x8>\n"
                 "42087c48: 3c3717b7 lui a5,0x3c371\n42087c4c: 00078793 mv a5,a5\n"
                 "42087c50: c11c sw a5,0(a0)\n")
        tables = {"LyraTheme": (0x3c370ff8, 28)}
        self.assertEqual(settings_theme.theme_vtables(block, tables), {"BaseTheme", "LyraTheme"})
        for old, new in [("mv a5,a5", "mv a5,a4"), ("0(a0)", "4(a0)"), ("sw a5", "sw a4")]:
            self.assertEqual(settings_theme.theme_vtables(block.replace(old, new), tables), {"BaseTheme"})
        with self.assertRaises(AssertionError):
            settings_theme.theme_vtables(block.replace("0x3c371", "0x3c372"), tables)

    def test_aligned_offset_table_needs_matching_registers(self):
        block = ("0c: 3c5826b7 lui a3,0x3c582\n10: abcdef00 addi a3,a3,-204 # 3c581f34 <data>\n"
                 "14: 3c582737 lui a4,0x3c582\n18: abcdef00 addi a4,a4,-68 # 3c581fbc <length>\n"
                 "1c: 3c5827b7 lui a5,0x3c582\n20: 00078793 mv a5,a5\n")
        self.assertEqual(screen_stack.language_tables(block), [0x3c581f34, 0x3c581fbc, 0x3c582000])
        with self.assertRaises(AssertionError):
            screen_stack.language_tables(block.replace("mv a5,a5", "mv a5,a4"))

    def test_aligned_language_table(self):
        getter = """100: 3c5826b7 lui a3,0x3c582
104: 00068693 mv a3,a3
108: 3c582737 lui a4,0x3c582
10c: 08870713 addi a4,a4,136
110: 3c5837b7 lui a5,0x3c583
114: ffc78793 addi a5,a5,-4"""
        self.assertEqual(screen_stack.language_tables(getter), [0x3c582000, 0x3c582088, 0x3c582ffc])
        with self.assertRaises(AssertionError):
            screen_stack.language_tables(getter.replace("mv a3,a3", "mv a3,a4"))

    def test_indexed_title_offset(self):
        im = Mock(objects={"LANGUAGE_CODES": (0, 8), "xp_core::i18n::ANCHORS_AR": (40, 4)})
        # EN, AR. Skip one English run, a shared reference and a local
        # reference to get to the first literal in the second block.
        data = b"\x0d\x80\x01\x10\0\x07\x12x\0"
        memory = {0: struct.pack("<II", 10, 13), 10: b"EN\0", 13: b"AR\0",
                  20: struct.pack("<I", 40), 24: struct.pack("<H", len(data)),
                  28: struct.pack("<I", 50), 40: b"\0\0", 42: b"\x06\0", 50: data}
        im.bytes_at.side_effect = lambda ptr, size: memory[ptr][:size]
        self.assertEqual(screen_stack.indexed_title(im, (20, 24, 28), "AR", 16), 57)
        memory[20] = struct.pack("<I", 44)
        with self.assertRaisesRegex(AssertionError, "wrong language entry"):
            screen_stack.indexed_title(im, (20, 24, 28), "AR", 16)
        memory[20] = struct.pack("<I", 40)
        memory[42] = b"\x05\0"
        with self.assertRaisesRegex(AssertionError, "wrong translation offset"):
            screen_stack.indexed_title(im, (20, 24, 28), "AR", 16)

    def test_indexed_title_needs_correct_language_and_fallback_glyphs(self):
        getter = """100: 3c5826b7 lui a3,0x3c582
104: 00068693 mv a3,a3
108: 3c582737 lui a4,0x3c582
10c: 08870713 addi a4,a4,136
110: 3c5828b7 lui a7,0x3c582
114: 0cc88893 addi a7,a7,204
118: 00f5f693 andi a3,a1,15"""
        im = Mock(objects={"ubuntu_12_bold": (0, 16), "LANGUAGE_CODES": (64, 140),
                           "xp_core::i18n::ANCHORS_AR": (128, 84), "xp_core::i18n::ANCHORS_FA": (212, 84)},
                  blocks={"xp_core::i18n::get": getter})
        memory = {0: struct.pack("<IIII", 0, 0, 16, 1), 16: struct.pack("<III", 0, 127, 0),
                  64: "خرابی سیستم".encode() + b"\0"}
        im.bytes_at.side_effect = lambda ptr, size: memory[ptr][:size]
        with patch.object(Path, "read_text", return_value="  STR_CRASH_TITLE,\n"), \
                patch.object(screen_stack, "indexed_title", return_value=64):
            with self.assertRaisesRegex(AssertionError, "wrong language entry for AR"):
                screen_stack.fallback_title_evidence(im)
            memory[64] = "تعطل النظام".encode() + b"\0"
            memory[16] = struct.pack("<III", 0, 0xFFFF, 0)
            with self.assertRaisesRegex(AssertionError, "STR_CRASH_TITLE"):
                screen_stack.fallback_title_evidence(im)
            im.blocks["xp_core::i18n::get"] = getter.replace("andi a3,a1,15", "andi a3,a1,31")
            with self.assertRaisesRegex(AssertionError, "unrecognized or mixed"):
                screen_stack.fallback_title_evidence(im)

    def test_modified_base_allowance_is_rejected(self):
        base = screen_stack.reference_totals()
        self.assertEqual(base["elf"], screen_stack.BASE)
        base["matched"]["legacy/crash"] += 16
        with tempfile.TemporaryDirectory() as directory:
            tampered = Path(directory) / "base.json.gz"
            tampered.write_bytes(gzip.compress(screen_stack.reference_bytes(base)))
            with patch.object(screen_stack, "PIN", tampered), self.assertRaisesRegex(ValueError, "pinned audit"):
                screen_stack.reference_totals()


if __name__ == "__main__":
    unittest.main()
