"""Settings measures the list through its own or the folded NativeHost adapter."""

import unittest

import settings_section as section


class SettingsHeight(unittest.TestCase):
    def selected(self, *targets):
        blocks = {section.PAINTED_HEIGHT: "", section.KO_HEIGHT: ""}
        blocks.update({name: "" for name in targets})
        blocks[section.ROWS] = "\n".join(f"addi a4,a4,82 # 42246052 <{name}>" for name in targets)
        return section.height_callback(blocks, section.ROWS)

    def test_charge_the_selected_frame(self):
        for name in (section.PAINTED_HEIGHT, section.KO_HEIGHT):
            with self.subTest(name=name):
                self.assertEqual(self.selected(name), name)

    def test_require_one_initializer(self):
        with self.assertRaisesRegex(AssertionError, "layout_rows"):
            self.selected()
        with self.assertRaisesRegex(AssertionError, "layout_rows"):
            self.selected(section.PAINTED_HEIGHT, section.KO_HEIGHT)

    def test_reject_unrelated_height(self):
        with self.assertRaises(AssertionError):
            self.selected("xp_ffi::app::other::height")
