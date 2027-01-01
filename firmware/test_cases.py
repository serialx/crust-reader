"""Protocol boundaries independent of the emulator installation."""
from pathlib import Path
from tempfile import TemporaryDirectory
import sys
import unittest
from unittest import mock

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
        self.assertEqual(cases.board_steps(["shot:dictionary-zip"]),
                         ["wait-log:Entering activity: DictionaryDefinition", "wait-quiet:2", "shot:dictionary-zip"])
        self.assertGreater(len(changed), len(steps))
        self.assertEqual([s for s in changed if not s.startswith("wait")], steps)
        self.assertEqual(cases.board_steps(["press:right", "shot:dictionary"]), ["press:right", "shot:dictionary"])

    def test_sd_hold_belongs_to_the_product_after_the_last_mark(self):
        tail = ["hmp:cont", "wait-log:Entering deep sleep"]
        marks = ["shot:sd-error", "mark:after-sd-error"]
        self.assertEqual(cases.board_steps(marks + tail), marks)
        for steps in (marks, ["shot:panel", *tail], [*marks, *tail, "shot:wake"]):
            self.assertEqual(cases.board_steps(steps), steps)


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
