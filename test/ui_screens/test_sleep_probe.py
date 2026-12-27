"""Bind the sleep allocation fault to one executable symbol before starting GDB."""
import unittest

from lane_kit.B.E.fixture_ext import sleep_symbol


class SleepProbeTests(unittest.TestCase):
    def test_overlay_entry_before_inner_draw(self):
        old = '421d4ee2 T xp_png_overlay\n'
        new = '422b423e t xp_ffi::png::overlay::draw\n'
        self.assertEqual(sleep_symbol(new + old, 'xp_png_overlay'), '0x421d4ee2')
        self.assertEqual(sleep_symbol(new, 'xp_png_overlay'), '0x422b423e')

    def test_missing_or_ambiguous_entry_names_the_symbol(self):
        with self.assertRaisesRegex(ValueError, 'xp_png_overlay.*xp_ffi::png::overlay::draw'):
            sleep_symbol('1000 T xp_png_overlay_other\n2000 D xp_png_overlay', 'xp_png_overlay')
        with self.assertRaisesRegex(ValueError, 'sl3_exit'):
            sleep_symbol('', 'sl3_exit')
        with self.assertRaisesRegex(ValueError, 'xp_png_overlay.*2'):
            sleep_symbol('1000 T xp_png_overlay\n2000 t xp_png_overlay', 'xp_png_overlay')
