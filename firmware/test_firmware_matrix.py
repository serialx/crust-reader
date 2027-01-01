"""Regression checks for the join's recording and card comparisons."""
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import compare_matrix as matrix
import matrix_replay


class MatrixTests(unittest.TestCase):
    def test_only_a_run_of_empty_selects_just_after_reset_is_a_probe(self):
        empty = matrix.EMPTY
        rows = [empty, "RESET", empty, empty, "12 1 data", empty, "RESET", empty]
        self.assertEqual(matrix.clean(rows), [empty, "RESET", "12 1 data", empty, "RESET"])
        self.assertEqual(matrix.clean(["RESET", "12 1 data", "12 1 data"]),
                         ["RESET", "12 1 data", "12 1 data"])

    def test_independent_gates(self):
        passing = dict(changes=0, files=True, calls=True, panel=True, product=7, refreshes=7, fsck=True)
        self.assertTrue(matrix.passed(passing))
        for field in ("files", "calls", "panel", "fsck"):
            self.assertFalse(matrix.passed({**passing, field: False}))
        self.assertFalse(matrix.passed(dict(passing, refreshes=8)))
        self.assertFalse(matrix.passed(dict(passing, changes=1)))
        self.assertFalse(matrix.passed(dict(passing, error="run failed")))

    def test_checker_warnings_fail_even_with_success_exit(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(matrix.card_check, "check") as check:
            check.return_value = subprocess.CompletedProcess([], 0, "", "Warning: 12 files, 123 KiB free\n")
            matrix.check_card(Path(tmp), {}, "x3", None)
            check.return_value = subprocess.CompletedProcess([], 0, "", "Warning: Found orphan\n")
            with self.assertRaises(ValueError):
                matrix.check_card(Path(tmp), {}, "x3", None)

    def test_step_adapter_preserves_keys_photos_and_heap_markers(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "steps"
            path.write_text("ready\npress:right\nshot:next\nheap:next\n")
            cmd = ["cli", "run", ".", "--script", path, "--trace"]
            matrix_replay.adapt(cmd, dict(wire_plugin="test"), root, "Home")
            self.assertEqual(path.read_text(), "wait-log:Home bands=\npress:right\nshot:next\nmark:heap-next\n")
            self.assertNotIn("--trace", cmd)
            with self.assertRaises(ValueError):
                matrix_replay.seed_asset(root, root, "/outside/missing.bin")


if __name__ == "__main__":
    unittest.main()
