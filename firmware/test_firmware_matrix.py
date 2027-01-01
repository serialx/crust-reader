"""Regression checks for the join's recording and card comparisons."""
import json
from pathlib import Path
import subprocess
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import patch

import compare_matrix as matrix
import matrix_replay


class MatrixTests(unittest.TestCase):
    def test_runs_in_the_same_pool_share_the_recorded_service_port(self):
        from contextlib import nullcontext

        with (tempfile.TemporaryDirectory() as tmp,
              patch.object(matrix_replay, "is_guard", return_value=True),
              patch.object(matrix_replay, "read", return_value={"slot": 1}),
              patch.object(matrix_replay.receipts, "slot", return_value=nullcontext()),
              patch.object(tempfile, "gettempdir", return_value=tmp)):
            for n in ("reader", "login"):
                out = Path(tmp) / n
                out.mkdir()
                with matrix_replay.reserve(SimpleNamespace(slots=1, out=out), "service/x3-o0-d0-" + n):
                    pass
            self.assertEqual(len(list(Path(tmp).rglob("*service1.port"))), 1)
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

    def test_blocked_migration_requires_the_recorded_failure_and_unchanged_files(self):
        name = "x3-o0-d0-opds-legacy"
        path = "/.crosspoint/opds.json"
        write = f"[ERR] [PERSIST] Failed to write {path}\n"
        save = f"[ERR] [PERSIST] Failed to resave {path} after format update\n"
        boot = write + save + "Entering activity: Boot\nEntering activity: Home\n"
        seed = {path: "original", path + ".tmp/keep.txt": "blocker"}
        entry = dict(name=name, seed=seed, card_files=seed.copy())
        with (tempfile.TemporaryDirectory() as tmp,
              patch.object(matrix.card_check, "check", return_value=subprocess.CompletedProcess([], 0, "", "")),
              patch.object(matrix.subprocess, "run")):
            root = Path(tmp)
            for side in ("before", "after"):
                run = root / side / name / "run"
                run.mkdir(parents=True)
                (run / "log.txt").write_text(boot + save)
                (root / side / "manifest.json").write_text(json.dumps(dict(runs=[entry])))
            (run / "read-back").mkdir()
            log = run / "read-back/log.txt"
            log.write_text(boot)

            def check(case=name):
                matrix.check_card(run, {"cli": "cli", "qemu": "qemu"}, case, "product")

            with patch.object(matrix.cases, "reference", return_value=root / "before" / name):
                check()
                with self.assertRaises(ValueError):
                    check("x3-o0-d0-opds")
                for changed in (boot + save, boot.replace(write, ""), boot.replace(path, "/other")):
                    log.write_text(changed)
                    with self.assertRaises(ValueError):
                        check()
                log.write_text(boot)
                (run / "log.txt").write_text(boot)
                with self.assertRaises(ValueError):
                    check()
                (run / "log.txt").write_text(boot + save)
                for filename in seed:
                    entry["card_files"] = {**seed, filename: "changed"}
                    (root / "after/manifest.json").write_text(json.dumps(dict(runs=[entry])))
                    with self.assertRaises(ValueError):
                        check()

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

    def test_sd_bookmark_observes_the_page_after_menu_exit(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "steps"
            steps = ["press:confirm", "wait-quiet:1", "shot:bookmark-saved", "shot:menu"]
            path.write_text("\n".join(steps) + "\n")
            cmd = ["cli", "run", ".", "--script", path, "--qemu-arg=-plugin"]
            matrix_replay.adapt(cmd, {}, root, "Home")
            self.assertEqual(path.read_text().splitlines(), [*steps[:2], "wait-log:Rendered page in", *steps[2:]])

    def test_wall_clock_clients_keep_their_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "steps"
            for name, paced, wait in (
                ("service/x3-o0-d0-reader", "on", "wait:10\n"),
                ("opds/x3-o0-d0-cancel", "on", ""),
                ("sync/x3-o0-d0-sleep", "on", ""),
                ("sync/x3-o0-d0-binary", "on", ""),
                ("sync/x3-o0-d0-device-ahead", "on", ""),
                ("sync/x3-o0-d0-pull", "on", ""),
                ("sync/x3-o0-d0-push", "on", ""),
                ("sync/x3-o0-d0-notes", "on", ""),
                ("sync/x3-o0-d0-first", "on", ""),
                ("service/x3-o0-d0-catalog", "off", ""),
            ):
                path.write_text("ready\npress:confirm\npress:confirm\nshot:open\n")
                cmd = ["cli", "run", ".", "--script", path, "--sleep", "off", "--wifi"]
                matrix_replay.adapt(cmd, dict(wire_plugin="test"), root, "Home", name)
                self.assertEqual(cmd[cmd.index("--sleep") + 1], paced)
                self.assertEqual(path.read_text(), "wait-log:Home bands=\n" + wait +
                                 "press:confirm\npress:confirm\nshot:open\n")

    def test_sync_waits_after_the_last_choice_that_reopens_the_reader(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "steps"
            for action in ("server-ahead", "device-ahead", "first", "pull", "push", "notes"):
                steps = matrix_replay.sync_lane.steps(action)
                path.write_text("\n".join(steps) + "\n")
                cmd = ["cli", "run", ".", "--script", path, "--sleep", "off", "--qemu-arg=-plugin"]
                matrix_replay.adapt(cmd, {}, root, "Home", "sync/x3-o0-d0-" + action)
                self.assertEqual(cmd[cmd.index("--sleep") + 1], "off")
                waits = [] if action == "notes" else [
                    "wait-log:Entering activity: EpubReader",
                    "wait-log:Rendered page in",
                    "wait-log:Going to low-power mode",
                ]
                self.assertEqual(path.read_text().splitlines(), [
                    "wait-log:Home bands=", *steps[1:-3], *waits, "wait-quiet:2", "shot:end", "mark:end",
                ])

    def test_checked_sleep_seconds_use_the_sync_lane_bounds(self):
        def session(seconds, method="POST"):
            call = dict(path="/api/v1/stats/sessions", method=method,
                        body='{"items":[{"seconds":%d}]}' % seconds)
            return dict(case="sleep", calls=[call])

        self.assertTrue(matrix_replay.sync_calls(session(16), session(15)))
        self.assertFalse(matrix_replay.sync_calls(session(16), session(17)))
        self.assertFalse(matrix_replay.sync_calls(session(16), session(16, "PUT")))


if __name__ == "__main__":
    unittest.main()
