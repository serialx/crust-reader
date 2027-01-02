"""Protocol boundaries independent of the emulator installation."""
from pathlib import Path
from tempfile import TemporaryDirectory
import sys
import unittest
from unittest import mock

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

    def test_slow_card_waits_preserve_inputs_and_all_captures(self):
        steps = ["press:confirm", "shot:image-large-gray", "press:right", "shot:image-large-mono",
                 "shot:dictionary-order", "mark:after"]
        changed = cases.board_steps(steps)
        self.assertEqual(cases.board_steps(["shot:dictionary-zip"]),
                         ["wait-log:Entering activity: DictionaryDefinition", "wait-quiet:2", "shot:dictionary-zip"])
        self.assertEqual(cases.board_steps(["shot:indic-list", "shot:indic-list-move"]),
                         ["wait-log:Reader list bands=", "shot:indic-list", "shot:indic-list-move"])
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

    def test_daily_walks_wait_for_the_last_cover_before_leaving_home(self):
        for activity, key in (("reader", "confirm"), ("settings", "up")):
            name = f"sleep-daily-{activity}-before"
            steps = ["wait-quiet:1", f"mark:before-{name}", f"press:{key}", f"shot:{name}"]
            self.assertEqual(cases.board_steps(steps), [steps[0], "wait-quiet:3", *steps[1:]])


class BreakpointTests(unittest.TestCase):
    def test_select_target_before_emulator_launch_and_propagate_failure(self):
        with mock.patch.object(sys, "path", [str(cases.SCREENS), *sys.path]):
            import fault
        for board, event, path, expected in [
            (True, "sd-error", "sd-error", "*guest_frame"),
            (False, "sd-error", "sd-error", "src/main.cpp:loop()"),
            (True, "panic-reset", "reset-cause", "*crust_boot_crash"),
            (False, "panic-reset", "reset-cause", "HalSystem::isRebootFromPanic()\nignore 1 1"),
        ]:
            with self.subTest(board=board, event=event), TemporaryDirectory() as tmp:
                folder = Path(tmp)
                with mock.patch.object(fault.subprocess, "Popen", side_effect=FileNotFoundError):
                    with self.assertRaises(FileNotFoundError):
                        fault.run_with_breakpoint(["emulator"], folder, folder, None, None, "gdb",
                                                  event, esp_hal=board)
                command = (folder / (path + ".gdb")).read_text()
                self.assertIn("hbreak " + expected + "\n", command)
                if board:
                    self.assertNotIn("ignore 1 1", command)


if __name__ == "__main__":
    unittest.main()
