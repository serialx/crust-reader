"""Host-only regression tests for scripts/gate.py. No PlatformIO or device access."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import gate
import gate_evidence as evidence


class GateTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.checkout = self.root / "checkout"
        self.checkout.mkdir()
        (self.checkout / "rust").mkdir()
        (self.checkout / "test").symlink_to(ROOT / "test")
        self.out = self.root / "out"
        self.store = self.root / "store"

    def invoke(self, *args, path=None):
        env = dict(os.environ, GIT_DIR=str(ROOT / ".git"), GIT_WORK_TREE=str(self.checkout))
        if path:
            env["PATH"] = str(path)
        result = subprocess.run([sys.executable, ROOT / "scripts/gate.py", "--out", self.out,
                                 "--parent", "HEAD", *args], cwd=self.checkout, env=env,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        summary = evidence.read(self.out / "summary.json")
        self.assertEqual(result.returncode == 0, summary["result"] == "passed", result.stderr)
        return result, summary["stages"]

    def fake_path(self):
        path = self.root / "bin"
        path.mkdir()
        (path / "git").symlink_to(shutil.which("git"))
        return path

    def hold_slots(self, *paths):
        script = (
            "import fcntl, sys\n"
            "locks = [open(path, 'a') for path in sys.argv[1:]]\n"
            "for lock in locks: fcntl.flock(lock, fcntl.LOCK_EX)\n"
            "print('locked', flush=True)\n"
            "sys.stdin.readline()\n"
        )
        process = subprocess.Popen(
            [sys.executable, "-B", "-c", script, *map(str, paths)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

        def release():
            if process.poll() is None:
                process.stdin.write("\n")
                process.stdin.flush()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            for stream in (process.stdin, process.stdout, process.stderr):
                stream.close()

        self.addCleanup(release)
        line = process.stdout.readline().strip()
        if line != "locked":
            self.fail(f"slot holder failed: {process.stderr.read()}")
        return process

    def slot_free(self, path):
        script = (
            "import fcntl, sys\n"
            "lock = open(sys.argv[1], 'a')\n"
            "fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)\n"
        )
        result = subprocess.run([sys.executable, "-B", "-c", script, str(path)],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        return result.returncode == 0

    def test_failed_stage_preserves_output_and_status(self):
        path = self.fake_path()
        cargo = path / "cargo"
        cargo.write_text("#!/bin/sh\necho failed >&2\nexit 17\n")
        cargo.chmod(0o755)
        result, stages = self.invoke("--stages", "rust", "host", "--jobs", "2", path=path)
        self.assertNotEqual(result.returncode, 0)
        stage = stages["rust"]
        self.assertEqual((stage["result"], stage["exit_status"]), ("failed", 17))
        command, = stage["commands"]
        self.assertEqual(command["argv"][:3], ["cargo", "test", "--locked"])
        self.assertEqual(command["exit_status"], 17)
        self.assertEqual((self.out / command["log"]).read_text(), "failed\n")
        self.assertEqual(stages["host"]["result"], "not_run")

    def test_ports_match_the_shared_x4_build(self):
        path = self.fake_path()
        program = path / "python3"
        program.write_text("#!/bin/sh\nexit 0\n")
        program.chmod(0o755)
        result, stages = self.invoke("--stages", "ports", path=path)
        self.assertEqual(result.returncode, 0)
        command, = stages["ports"]["commands"]
        self.assertEqual(command["argv"], ["python3", "scripts/check_rust_ports.py", "--ssd1677-resident"])

    def test_missing_program_is_not_run(self):
        result, stages = self.invoke("--stages", "rust", path=self.fake_path())
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(stages["rust"]["result"], "not_run")
        self.assertIsNone(stages["rust"]["exit_status"])
        self.assertIn("cargo", result.stderr)

    def test_rejects_wrong_harness_even_under_correct_key(self):
        bundle = evidence.bundle_path(self.store, gate.revision("HEAD"))
        (bundle / "before").mkdir(parents=True)
        (bundle / "before/manifest.json").write_text('{"harness_sha256":{"capture.py":"bad"}}')
        result, stages = self.invoke("--store", self.store, "--stages", "compare")
        self.assertIn("harness hash mismatch", result.stderr)
        self.assertEqual(stages["baseline"]["result"], "failed")
        self.assertEqual(stages["compare"]["result"], "not_run")

    def test_does_not_fall_back_to_another_revision(self):
        evidence.bundle_path(self.store, "other").mkdir(parents=True)
        result, stages = self.invoke("--store", self.store, "--stages", "default")
        self.assertIn("No baseline matching revision", result.stderr)
        self.assertEqual(stages["default"]["result"], "not_run")

    def test_default_order_and_stop_on_missing_baseline(self):
        result, stages = self.invoke("--store", self.store)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(list(stages), ["baseline", "format", "rust", "host", "default",
                                        "ports", "analysis", "stack", "boards", "ui_oracle",
                                        "capture", "compare", "heap"])
        self.assertTrue(all(stages[name]["result"] == "not_run" for name in gate.STAGES))

    def test_rejects_stale_candidate(self):
        source = self.root / "old"
        source.mkdir()
        (source / "summary.json").write_text('{"revision":"old"}')
        result, stages = self.invoke("--source", source, "--stages", "capture")
        self.assertIn("different candidate revision", result.stderr)
        self.assertEqual(stages["capture"]["result"], "failed")

    def test_failing_capture_releases_slot_and_preserves_frozen_files(self):
        path = self.fake_path()
        pio = path / "pio"
        pio.write_text("#!/bin/sh\nexit 0\n")
        pio.chmod(0o755)
        build = self.checkout / ".pio/build/ui_oracle"
        build.mkdir(parents=True)
        for name in evidence.ARTIFACTS:
            (build / name).write_bytes(b"test")
        slot = self.root / "slot"
        identity = self.root / "identity.json"
        identity.write_text("{}")
        with patch.dict(os.environ, PLATFORMIO_CORE_DIR=str(self.root / "core")):
            os.environ.pop("PLATFORMIO_PACKAGES_DIR", None)
            result, stages = self.invoke("--stages", "ui_oracle", "capture", "--identity", identity,
                                         "--groups", "no-such-group", "--slots", slot, path=path)
        self.assertEqual(stages["ui_oracle"]["result"], "passed", result.stderr)
        build_command, = stages["ui_oracle"]["commands"]
        self.assertEqual(build_command["environment"]["PLATFORMIO_PACKAGES_DIR"],
                         str((self.root / "core/packages").resolve()))
        self.assertEqual(stages["capture"]["result"], "failed")
        self.assertIn("Unknown group", (self.out / "capture.log").read_text())
        self.assertTrue(slot.is_file())
        self.assertTrue(self.slot_free(slot))
        snapshot = self.out / "capture-build"
        self.assertEqual(snapshot.stat().st_mode & 0o222, 0)
        snapshot.chmod(0o755)
        for name in evidence.ARTIFACTS:
            self.assertEqual((snapshot / name).stat().st_mode & 0o222, 0)

    def test_refuse_failed_run_for_publication(self):
        source = self.root / "failed"
        source.mkdir()
        (source / "summary.json").write_text('{"result":"failed"}')
        result, stages = self.invoke("--publish", source, "--store", self.store)
        self.assertIn("requires successful results", result.stderr)
        self.assertEqual(stages["publish"]["result"], "failed")
        self.assertFalse(self.store.exists())

    def test_busy_slot_is_untouched_and_own_slot_released_on_error(self):
        busy, free = self.root / "busy", self.root / "free"
        self.hold_slots(busy)
        with self.assertRaises(KeyboardInterrupt):
            with gate.slot([busy, free], "my task"):
                self.assertTrue(free.is_file())
                self.assertFalse(self.slot_free(free))
                raise KeyboardInterrupt
        self.assertTrue(free.is_file())
        self.assertFalse(self.slot_free(busy))
        self.assertTrue(self.slot_free(free))

    def test_default_slots_match_the_machine_pool(self):
        for cores, count in ((18, 12), (12, 8), (8, 5), (1, 1), (None, 1)):
            with self.subTest(cores=cores), patch.object(gate.os, "cpu_count", return_value=cores):
                self.assertEqual(gate.default_slots(),
                                 [Path(f"/tmp/crust/emulator.slot{n}") for n in range(1, count + 1)])

    def test_slot_held_by_flock_from_another_process_is_skipped(self):
        held, free = self.root / "held", self.root / "free"
        self.hold_slots(held)
        with gate.slot([held, free]):
            self.assertTrue(free.is_file())
            self.assertEqual(free.stat().st_size, 0)
            self.assertFalse(self.slot_free(free))
            self.assertFalse(self.slot_free(held))
        self.assertTrue(free.is_file())
        self.assertTrue(self.slot_free(free))

    def test_existing_unlocked_zero_byte_file_is_taken(self):
        path = self.root / "slot"
        path.write_bytes(b"")
        with patch.object(gate.time, "sleep", side_effect=RuntimeError("unexpected wait")) as delay:
            with gate.slot([path]):
                self.assertEqual(path.stat().st_size, 0)
                self.assertFalse(self.slot_free(path))
        delay.assert_not_called()
        self.assertTrue(path.is_file())
        self.assertEqual(path.stat().st_size, 0)
        self.assertTrue(self.slot_free(path))

    def test_all_three_slots_held_waits_and_leaves_them_untouched(self):
        slots = [self.root / f"slot{n}" for n in (1, 2, 3)]
        self.hold_slots(*slots)
        with patch.object(gate.time, "sleep", side_effect=RuntimeError("all slots busy")) as delay:
            with self.assertRaisesRegex(RuntimeError, "all slots busy"):
                with gate.slot(slots):
                    self.fail("acquired a held slot")
        delay.assert_called_once_with(60)
        for path in slots:
            self.assertTrue(path.is_file())
            self.assertEqual(path.stat().st_size, 0)
            self.assertFalse(self.slot_free(path))

    def test_analysis_isolates_packages_and_build_from_default(self):
        path = self.fake_path()
        pio = path / "pio"
        pio.write_text("#!/bin/sh\nexit 0\n")
        pio.chmod(0o755)
        with patch.dict(os.environ, PLATFORMIO_CORE_DIR=str(self.root / "core")):
            os.environ.pop("PLATFORMIO_PACKAGES_DIR", None)
            result, stages = self.invoke("--stages", "analysis", path=path)
        self.assertEqual(result.returncode, 0)
        command, = stages["analysis"]["commands"]
        self.assertEqual(command["argv"], ["pio", "check", "--fail-on-defect", "low",
                                           "--fail-on-defect", "medium", "--fail-on-defect", "high"])
        self.assertEqual(command["environment"]["PLATFORMIO_BUILD_DIR"],
                         str((self.checkout / ".pio/check").resolve()))
        self.assertEqual(command["environment"]["PLATFORMIO_PACKAGES_DIR"],
                         str((self.root / "core/cppcheck-packages").resolve()))

    def test_failed_analysis_keeps_explicit_package_cache(self):
        path = self.fake_path()
        pio = path / "pio"
        pio.write_text('#!/bin/sh\necho "$PLATFORMIO_PACKAGES_DIR"\nexit 17\n')
        pio.chmod(0o755)
        packages = self.root / "custom-check-packages"
        with patch.dict(os.environ, PLATFORMIO_CORE_DIR=str(self.root / "core"),
                        PLATFORMIO_PACKAGES_DIR=str(packages)):
            result, stages = self.invoke("--stages", "analysis", "stack", path=path)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(stages["analysis"]["exit_status"], 17)
        self.assertEqual((self.out / "check.log").read_text().strip(), str(packages))
        self.assertEqual(stages["stack"]["result"], "not_run")

    def test_board_classes_and_job_limit(self):
        path = self.fake_path()
        pio = path / "pio"
        pio.write_text("#!/bin/sh\nexit 0\n")
        pio.chmod(0o755)
        result, stages = self.invoke("--stages", "boards", "--cores", self.root / "cores",
                                     "--jobs", "2", path=path)
        self.assertEqual(result.returncode, 0)
        commands = stages["boards"]["commands"]
        self.assertEqual([c["argv"][4] for c in commands], list(gate.BOARDS))
        for command in commands:
            self.assertEqual(command["argv"][-2:], ["-j", "2"])
            self.assertIn("--disable-auto-clean", command["argv"])
        envs = [c["environment"] for c in commands]
        constraint = Path(envs[0]["UV_CONSTRAINT"])
        pin = constraint.read_text().split("pioarduino==")[1].strip()
        self.assertIn(f"platformio-core/archive/refs/tags/v{pin}.zip", (ROOT / ".github/workflows/ci.yml").read_text())
        self.assertEqual(len({env["PLATFORMIO_BUILD_DIR"] for env in envs}), len(gate.BOARDS))
        for key in ["PLATFORMIO_CORE_DIR", "PLATFORMIO_PACKAGES_DIR", "PLATFORMIO_PLATFORMS_DIR"]:
            self.assertNotEqual(envs[0][key], envs[1][key])
            self.assertNotEqual(envs[-2][key], envs[1][key])
            self.assertEqual(envs[1][key], envs[2][key])

    def test_heap_samples_keep_banks_separate_and_ignore_other_activities(self):
        sys.path.insert(0, str(ROOT / gate.UI))
        self.addCleanup(sys.path.pop, 0)
        directory = self.root / "case/run"
        directory.mkdir(parents=True)
        markers = [dict(t=t, name=f"{label}-home", step="mark")
                   for t, label in [(1, "before"), (5, "after")]]
        lines = ["Entering activity: Home", "[MEM] Free: 20", "[MEM] PSRAM: Free: 50",
                 "Entering activity: Other", "[MEM] Free: 10"]
        console = [dict(t=i, line=line) for i, line in enumerate(lines)]
        for row in console:
            if "[MEM]" in row["line"]:
                row["line"] += " bytes, Total: 100 bytes, Min Free: 8 bytes, MaxAlloc: 7 bytes"
        for filename, rows in [("console", console), ("run", markers)]:
            (directory / f"{filename}.jsonl").write_text("\n".join(map(json.dumps, rows)))
        run = dict(artifact_dir="case", screens=[dict(id="home", activity_expected="Home")])
        samples = evidence.samples(self.root, run)["home"]
        self.assertEqual(samples["internal"], dict(free=20, minimum=8, largest=7))
        self.assertEqual(samples["psram"]["free"], 50)


if __name__ == "__main__":
    unittest.main()
