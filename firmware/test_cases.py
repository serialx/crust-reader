"""Protocol boundaries independent of the emulator installation."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import cases


class CaseTests(unittest.TestCase):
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
