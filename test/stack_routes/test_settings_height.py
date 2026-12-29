"""Check the borrowed Resources vtable and its synchronous indirect call."""

import unittest

import settings_section as section


class SettingsHeight(unittest.TestCase):
    def selected(self, word=123, *, load="lw a7,24(s3)", call="jalr a7", between="mv a0,s3"):
        blocks = {
            section.ROWS: "addi a4,a4,82 # 3c448000 <table>",
            section.CONTENT: "\n".join((load, between, call)),
        }
        return section.height_binding(blocks, section.ROWS, {0x3c448018: word}.get, 123)

    def test_charge_the_selected_frame(self):
        _, _, calls = self.selected()
        self.assertEqual(calls, [("lw a7,24(s3)", "jalr a7", "a7")])

    def test_require_height_initializer(self):
        for word in (None, 0, 124):
            with self.subTest(word=word), self.assertRaisesRegex(AssertionError, "layout_rows"):
                self.selected(word)

    def test_require_call_through_height_slot(self):
        for kwargs in (dict(load="lw a7,20(s3)"), dict(load="lw a7,24(sp)"),
                       dict(call="jalr a5"), dict(between="mv a7,a3"), dict(between="jal foo")):
            with self.subTest(**kwargs), self.assertRaisesRegex(AssertionError, "missing Resources"):
                self.selected(**kwargs)
