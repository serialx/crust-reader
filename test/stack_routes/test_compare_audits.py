"""A reporting line does not replace the stack ceilings."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("compare_audits.py")


class AuditDifference(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.original = {"loop/replay/xp_draw": (768, 1024), "render/paint": (832, 1024)}
        self.write("old", self.original)

    def write(self, name, rows):
        target = self.root / name / "stack-gh-release/release"
        target.mkdir(parents=True, exist_ok=True)
        (target / "coverage.json").write_text(json.dumps({"rows": len(rows)}))
        with (target / "physical.tsv").open("w") as out:
            print("task\tkey\tbound\tceiling", file=out)
            for key, (value, limit) in rows.items():
                print(*key.split("/", 1), value, limit, sep="\t", file=out)

    def compare(self, rows, *options, status=0):
        self.write("new", rows)
        result = subprocess.run([sys.executable, SCRIPT, self.root / "old", self.root / "new", *options],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def test_equal(self):
        self.assertIn("no difference", self.compare(self.original))

    def test_removed_function_needs_exact_name(self):
        changed = {"loop/replay/xp_draw_rows": (768, 1024), "render/paint": (832, 1024)}
        names = self.root / "removed"
        names.write_text("xp_draw_rows\n")
        result = self.compare(changed, "--removed-functions", names, status=1)
        self.assertIn("removed family loop/replay: 1", result)
        self.assertIn("added family loop/replay: 1", result)
        self.assertIn("loop/replay/xp_draw\tunexplained", result)
        names.write_text("xp_draw\n")
        self.assertIn("loop/replay/xp_draw\txp_draw", self.compare(changed, "--removed-functions", names))

    def test_any_changed_ceiling_fails(self):
        for ceiling in (1008, 1040):
            changed = {**self.original, "render/paint": (832, ceiling)}
            self.assertIn(f"ceiling\trender/paint\t1024\t{ceiling}", self.compare(changed, status=1))

    def test_crossing_requires_an_exact_key_and_reason(self):
        key = "loop/replay/xp_draw"
        changed = {**self.original, key: (784, 1024)}
        self.assertIn(f"crossed\t{key}", self.compare(changed, status=1))
        self.assertIn("bound +16 B: 1", self.compare(changed, "--spare", "240"))
        reasons = self.root / "accepted"
        reasons.write_text(f"{key}\t\n")
        self.assertIn("REASON", self.compare(changed, "--accept-crossings", reasons, status=2))
        reasons.write_text(f"{key}_rows\tdifferent route\n")
        self.compare(changed, "--accept-crossings", reasons, status=1)
        reasons.write_text(f"{key}\theader frame\n")
        self.assertIn(f"accepted crossing: header frame\t{key}", self.compare(changed, "--accept-crossings", reasons))

    def test_already_below_only_reports(self):
        changed = {**self.original, "render/paint": (848, 1024)}
        self.assertIn("below\trender/paint\t832\t848\t1024\t176", self.compare(changed))


if __name__ == "__main__":
    unittest.main()
