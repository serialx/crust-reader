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

    def test_slow_card_waits_preserve_inputs_and_all_captures(self):
        steps = ["press:confirm", "shot:image-large-gray", "press:right", "shot:image-large-mono",
                 "shot:dictionary-order", "mark:after"]
        changed = cases.board_steps(steps)
        self.assertGreater(len(changed), len(steps))
        self.assertEqual([s for s in changed if not s.startswith("wait")], steps)
        self.assertEqual(cases.board_steps(["press:right", "shot:dictionary"]), ["press:right", "shot:dictionary"])

    def test_sd_error_releases_the_held_key_and_completes_sleep(self):
        steps = ["shot:sd-error", "mark:after-sd-error", "hmp:cont", "wait-log:Entering deep sleep"]
        self.assertEqual(cases.board_steps(steps), steps)

    def test_daily_home_waits_for_the_covers_before_the_first_capture_only(self):
        for count in (2, 3):
            mark = f"shot:sleep-daily-home-{count}"
            steps = ["ready", mark + "-before", "press:power:1600", mark, mark + "-awake"]
            self.assertEqual(cases.board_steps(steps), ["ready", "wait-quiet:3", *steps[1:]])
        other = ["shot:sleep-daily-reader-before", "shot:sleep-daily-home-2-awake", "shot:panel"]
        self.assertEqual(cases.board_steps(other), other)


if __name__ == "__main__":
    unittest.main()
