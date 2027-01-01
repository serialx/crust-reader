"""Protocol boundaries independent of the emulator installation."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import cases


class CaseTests(unittest.TestCase):
    def test_x4_software_reset_is_not_a_refresh(self):
        self.assertEqual(cases.refresh_command("x4-o0-d0-xtc-gray"), 0x20)
        self.assertEqual(cases.refresh_command("x4-o0-d1-panel-uc8179-images"), 0x12)
        self.assertEqual(cases.refresh_command("x3-o0-d0-home-theme-2"), 0x12)
        with self.assertRaises(ValueError):
            cases.reference("x4-../outside")

    def test_reject_unknown_or_empty_capture(self):
        with self.assertRaises(ValueError):
            cases.reference("../outside")
        with TemporaryDirectory() as folder:
            with self.assertRaises(ValueError):
                cases.photos(Path(folder))

    def test_sd_hold_belongs_to_the_product_after_the_last_mark(self):
        tail = ["hmp:cont", "wait-log:Entering deep sleep"]
        marks = ["shot:sd-error", "mark:after-sd-error"]
        self.assertEqual(cases.board_steps(marks + tail), marks)
        for steps in (marks, ["shot:panel", *tail], [*marks, *tail, "shot:wake"]):
            self.assertEqual(cases.board_steps(steps), steps)


if __name__ == "__main__":
    unittest.main()
