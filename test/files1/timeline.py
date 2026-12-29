"""Check both X3 button timeline anchors against the recorded guest intervals."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "rust/crates/crust-sim"), str(ROOT / "test/ui_screens")]
import settings_run


class AnchorTests(unittest.TestCase):
    def presses(self, start):
        steps = [start,
                 dict(step="mark", guest_ms=12666),
                 dict(step="press", guest_ms=13683, key="confirm", hold_ms=150),
                 dict(step="wait", guest_ms=14400),
                 dict(step="press", guest_ms=15001, key="down", hold_ms=80)]
        with tempfile.TemporaryDirectory() as tmp:
            run, busy = Path(tmp) / "run.jsonl", Path(tmp) / "busy"
            run.write_text("".join(json.dumps(dict(s, type="step", ok=True)) + "\n" for s in steps))
            busy.write_text("0 1 0")
            case = settings_run.samples(run, busy, dict(gauge_overrides={}, default_display_percent=80, theme=1))
        buttons = dict(line.split(" ", 1) for line in case.splitlines())["buttons"]
        return list(map(int, buttons.split()[-8:]))

    def test_ready_keeps_guest_clock(self):
        self.assertEqual(self.presses(dict(step="ready", guest_ms=12642, home_fw_ms=3420)),
                         [12666, 2, 12816, 0, 14400, 32, 14480, 0])

    def test_wait_log_anchors_at_firmware_time(self):
        self.assertEqual(self.presses(dict(step="wait-log", guest_ms=12642, fw_ms=2416)),
                         [2440, 2, 2590, 0, 4174, 32, 4254, 0])


if __name__ == "__main__":
    unittest.main()
