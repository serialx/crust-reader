"""A reporting line does not replace the stack ceilings."""
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import compare_audits
import owned_routes

SCRIPT = Path(__file__).with_name("compare_audits.py")


class ReplaySites(unittest.TestCase):
    @staticmethod
    def bounds(*rows, **options):
        data = dict(routes=rows, matched={}, tails=[dict(chain=["tail"], extra=0)])
        result = owned_routes.Bounds()
        result.replays(data, "stack", {"loop": 8192}, set(), lambda chain, *_: chain, set(), **options)
        return result

    @staticmethod
    def row(prefix, *targets, total=512):
        return dict(task="loop", prefix=prefix, pc="42000000", total=total,
                    targets={name: dict(tail=0, total=total) for name in targets})

    def test_unstable_prefix_before_empty_prefix(self):
        extra = self.row(["inlined"], "release")
        kept = self.row([], "release")
        before = list(owned_routes.replay_sites([extra, kept], "stack", set(), {}))
        after = list(owned_routes.replay_sites([kept], "stack", set(), {}))
        self.assertEqual(before[1][2], after[0][2])
        self.assertNotEqual(before[0][2], after[0][2])

    def test_one_sided_feed_does_not_renumber_releases(self):
        feed = self.row(["paint"], "draw")
        releases = [self.row(["drain"], "release"), self.row(["replace"], "release", total=640)]
        before = self.bounds(feed, *releases)
        after = self.bounds(*releases)
        for site, index in after.sites.items():
            self.assertEqual(before.sites[site], index + 1)
            self.assertEqual(before.rows[site + "/release"], after.rows[site + "/release"])

    def test_target_sets_separate_occurrences(self):
        paint = self.row(["source"], "paint", "read")
        release = self.row(["source"], "release", "read")
        before = self.bounds(paint, release)
        after = self.bounds(release, self.row(["source"], "read", "paint"))
        self.assertEqual(before.rows, after.rows)
        keys = [key for key in before.rows if "/site/" in key]
        self.assertEqual(len(keys), 4)
        for key in keys:
            site = "/".join(key.split("/")[:5])  # owned_frames.compare
            self.assertEqual(before.sites[site], 1 - after.sites[site])

    def test_repeated_dispatches_keep_order(self):
        before = self.bounds(self.row(["caller"], "paint"), self.row(["caller"], "paint", total=640))
        first, second = before.sites
        self.assertEqual(first.rsplit("/", 1)[0], second.rsplit("/", 1)[0])
        self.assertTrue(first.endswith("/1"))
        self.assertTrue(second.endswith("/2"))
        self.assertEqual(before.rows[second + "/paint"][0], 640)

    def test_dispatch_kind_and_mode_survive_relocation(self):
        row = self.row(["caller"], "paint")
        moved = dict(row, pc="42100000")
        before = self.bounds(row, dispatches={row["pc"]: ("feed", "upload")})
        for dispatch in [("feed", "upload"), ("feed", "capture"), ("release", "upload")]:
            after = self.bounds(moved, dispatches={moved["pc"]: dispatch})
            self.assertEqual(before.sites == after.sites, dispatch == ("feed", "upload"))

    def test_lost_row_reports_once_and_checks_every_target(self):
        row = self.row(["caller", "dispatch"], "paint", "release")
        before = self.bounds(row)
        old = {key: value[:2] for key, value in before.rows.items() if "/site/" in key}
        for removed, status in [(set(), 1), ({"paint"}, 1), ({"paint", "release"}, 0)]:
            output = StringIO()
            with redirect_stdout(output):
                result = compare_audits.compare((old, {}), ({}, {}), 256, removed, {}, (before.site_details, {}))
            self.assertEqual(result, status)
            report = output.getvalue()
            self.assertEqual(report.count("before only:"), 1)
            self.assertIn("loop row 0, PC 42000000", report)
            self.assertIn("caller -> dispatch", report)
            self.assertIn(f"2 targets, largest bound 512 B, {2 - len(removed)} unexplained", report)
            self.assertNotIn("removed\t", report)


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
