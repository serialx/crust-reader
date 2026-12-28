"""Exercise release selection with local files and gh release view responses."""
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / ".github/scripts/release_assets.py"
TAG = "2.1.0-crust.9"


def matrix(workflow):
    source = (ROOT / ".github/workflows" / workflow).read_text()
    return re.findall(r"- pio_env: (\S+)\s+device: (\S+)\s+mcu: (\S+)", source)


class ReleaseAssetsTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dist = Path(tmp.name)
        self.files = {f"crust-{TAG}-{device}.bin" for _, device, _ in matrix("release.yml")} | {"LICENSE"}
        for name in self.files:
            (self.dist / name).write_bytes(b"built")

    def run_script(self, existing=(), check_only=False, **changes):
        release = dict(tagName=TAG, isDraft=False, isPrerelease=False, publishedAt="2026-12-01T00:00:00Z",
                       assets=[{"name": name} for name in existing])
        release.update(changes)
        args = [sys.executable, SCRIPT, "--", TAG]
        if not check_only:
            args.append(self.dist)
        return subprocess.run(args, input=json.dumps(release), capture_output=True, text=True)

    def assert_uploads(self, result, expected):
        self.assertCountEqual(result.stdout.splitlines(), [str(self.dist / name) for name in expected])

    def test_final_profiles_match_candidates(self):
        candidates = matrix("release_candidate.yml")
        self.assertEqual(len(candidates), 10)
        self.assertCountEqual(matrix("release.yml"),
                              [(env.removesuffix("_rc"), device, mcu) for env, device, mcu in candidates])

    def test_new_release(self):
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.files), 11)
        self.assert_uploads(result, self.files)

    def test_backfill_preserves_old_assets(self):
        existing = {f"crust-{TAG}-x3-x4.bin", "LICENSE"}
        result = self.run_script(existing)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_uploads(result, self.files - existing)

    def test_complete_release_needs_no_uploads(self):
        result = self.run_script(self.files)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_uploads(result, [])

    def test_failed_board_keeps_other_uploads_and_reports_name(self):
        missing = f"crust-{TAG}-onepage.bin"
        (self.dist / missing).unlink()
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(missing, result.stderr)
        self.assert_uploads(result, self.files - {missing})

    def test_wrong_filename_is_never_uploaded(self):
        wrong = "crust-2.1.0-crust.8-x3-x4.bin"
        (self.dist / wrong).write_bytes(b"wrong tag")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(wrong, result.stderr)
        self.assert_uploads(result, self.files)

    def test_empty_file_is_refused(self):
        (self.dist / "LICENSE").write_bytes(b"")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assert_uploads(result, self.files - {"LICENSE"})

    def test_check_before_build_and_recheck_before_upload(self):
        result = self.run_script(check_only=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_uploads(result, [])
        for changes in (dict(isDraft=True), dict(isPrerelease=True), dict(publishedAt=None), dict(tagName="other")):
            for check_only in (True, False):
                with self.subTest(changes=changes, check_only=check_only):
                    result = self.run_script(check_only=check_only, **changes)
                    self.assertNotEqual(result.returncode, 0)
                    self.assert_uploads(result, [])


if __name__ == "__main__":
    unittest.main()
