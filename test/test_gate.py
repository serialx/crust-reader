"""Host-only regression tests for scripts/gate.py. No PlatformIO or device access."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import gate
import gate_evidence as evidence
import gate_store


def fake_build(path, **changes):
    path.mkdir()
    for name in gate_store.ARTIFACTS:
        (path / name).write_bytes(changes.get(name.replace(".", "_"), name.encode()))
    return path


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
        self.assertGreater(command["peak_rss_bytes"], 0)
        self.assertAlmostEqual(command["cpu_seconds"], command["user_seconds"] + command["sys_seconds"], places=5)
        table = evidence.read(self.out / "summary.json")["cost"]
        self.assertEqual([row["stage"] for row in table["stages"]], ["rust"])
        self.assertEqual(table["cpu_seconds"], command["cpu_seconds"])
        self.assertIn("CPU s", result.stdout)
        self.assertEqual((self.out / command["log"]).read_text(), "failed\n")
        self.assertEqual(stages["host"]["result"], "not_run")

    def test_idiom_captures_c3_and_checks_counts(self):
        path = self.fake_path()
        for name in ("cargo", "python3"):
            tool = path / name
            tool.write_text("#!/bin/sh\necho result\n")
            tool.chmod(0o755)
        result, stages = self.invoke("--stages", "idiom", path=path)
        self.assertEqual(result.returncode, 0)
        clippy, check = stages["idiom"]["commands"]
        self.assertEqual(clippy["argv"][:2], ["cargo", "clippy"])
        self.assertEqual(clippy["cwd"], "rust")
        self.assertIn("riscv32imc-unknown-none-elf", clippy["argv"])
        self.assertIn("ssd1677-resident", " ".join(clippy["argv"]))
        self.assertEqual(check["argv"], ["python3", "scripts/idiom_ratchet.py", "check",
                                        "--clippy", str(self.out.resolve() / "clippy.jsonl"), "--json"])
        for name in ("clippy.jsonl", "idiom-counts.json"):
            self.assertEqual((self.out / name).read_text(), "result\n")

    def test_idiom_stops_at_compilation_or_count_failure(self):
        path = self.fake_path()
        for name in ("cargo", "python3"):
            tool = path / name
            tool.write_text("#!/bin/sh\nexit 7\n")
            tool.chmod(0o755)
        for n in (1, 2):
            self.out = self.root / f"failure-{n}"
            result, stages = self.invoke("--stages", "idiom", "host", path=path)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(stages["idiom"]["exit_status"], 7)
            self.assertEqual(len(stages["idiom"]["commands"]), n)
            self.assertEqual(stages["host"]["result"], "not_run")
            (path / "cargo").write_text("#!/bin/sh\nexit 0\n")

    def test_ports_match_the_shared_x4_build(self):
        path = self.fake_path()
        program = path / "python3"
        program.write_text("#!/bin/sh\nexit 0\n")
        program.chmod(0o755)
        result, stages = self.invoke("--stages", "ports", path=path)
        self.assertEqual(result.returncode, 0)
        command, logs = stages["ports"]["commands"]
        self.assertEqual(logs["argv"], ["python3", "scripts/check_service_logs.py"])
        self.assertEqual(command["argv"], ["python3", "scripts/check_rust_ports.py", "--ssd1677-resident"])

    def test_release_stack_builds_and_audits_the_shipping_profile(self):
        path = self.fake_path()
        for name in ("pio", "python3"):
            tool = path / name
            tool.write_text("#!/bin/sh\nexit 0\n")
            tool.chmod(0o755)
        result, stages = self.invoke("--stages", "release_stack", path=path)
        self.assertEqual(result.returncode, 0)
        build, audit = stages["release_stack"]["commands"]
        self.assertEqual(build["argv"], ["pio", "run", "--disable-auto-clean", "-e", "gh_release", "-j", "3"])
        self.assertEqual(audit["argv"], ["python3", "test/stack_routes/audit.py", "--gh-release", "--elf",
                                         ".pio/build/gh_release/firmware.elf", "--out",
                                         str(self.out.resolve() / "stack-gh-release")])

    def test_prebuilt_release_audit_failure_stops_the_gate(self):
        path = self.fake_path()
        tool = path / "python3"
        tool.write_text("#!/bin/sh\necho 'unresolved route edges: clear -> delete' >&2\nexit 2\n")
        tool.chmod(0o755)
        result, stages = self.invoke("--stages", "release_stack", "boards", "--release-elf", "join/firmware.elf",
                                     path=path)
        self.assertNotEqual(result.returncode, 0)
        stage = stages["release_stack"]
        self.assertEqual((stage["result"], stage["exit_status"]), ("failed", 2))
        audit, = stage["commands"]
        self.assertEqual(audit["argv"][2:5], ["--gh-release", "--elf", "join/firmware.elf"])
        self.assertIn("clear -> delete", (self.out / audit["log"]).read_text())
        self.assertEqual(stages["boards"]["result"], "not_run")

    def test_boards_add_cache_counts_even_if_last_build_fails(self):
        path = self.fake_path()
        pio = path / "pio"
        pio.write_text('#!/bin/sh\necho direct_cache_hit >> "$CCACHE_STATSLOG"\n'
                       'case "$*" in *x4pro*) echo cache_miss >> "$CCACHE_STATSLOG"; exit 9;; esac\n')
        pio.chmod(0o755)
        # Keep the fake pio counts out of the host stage that runs these tests.
        with patch.dict(os.environ, CCACHE_STATSLOG=str(self.root / "fake-ccache.log")):
            result, _ = self.invoke("--stages", "boards", "--boards", "sticky", "x4pro",
                                    "--cores", self.root / "cores", path=path)
        self.assertNotEqual(result.returncode, 0)
        table = evidence.read(self.out / "summary.json")["cost"]
        for row in (table, table["stages"][0]):
            self.assertEqual((row["ccache_hits"], row["ccache_misses"]), (2, 1))
        self.assertRegex(result.stdout, r"boards .*\s2\s+1\s+failed")

    def host_run(self, failing):
        path = self.fake_path()
        for name in ("python3", "node", "rustc", "cmake"):
            program = path / name
            program.write_text('#!/bin/sh\ncase "$*" in *' + failing + '*) echo broken; exit 9;; esac\necho ' +
                               str(self.root / "rust/lib") + "\n")
            program.chmod(0o755)
        (self.root / "rust/bin").mkdir(parents=True)
        (self.root / "rust/bin/llvm-nm").write_text("")
        return self.invoke("--stages", "host", path=path)

    def test_host_stage_runs_gate_and_screen_tool_tests(self):
        _, stages = self.host_run("no-failure")
        ran = [c["argv"][2:] for c in stages["host"]["commands"] if c["argv"][:2] == ["python3", "-m"]]
        self.assertIn(["unittest", "discover", "-s", "test", "-p", "test_gate.py"], ran)
        self.assertTrue((self.out / "gate-tests.log").is_file())
        self.assertIn(["unittest", "discover", "-s", "test/ui_screens", "-p", "test_*.py"], ran)
        self.assertTrue((self.out / "ui-screens.log").is_file())

    def test_failed_gate_test_fails_the_host_stage(self):
        result, stages = self.host_run("test_gate.py")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual((stages["host"]["result"], stages["host"]["exit_status"]), ("failed", 9))
        self.assertEqual((self.out / "gate-tests.log").read_text(), "broken\n")

    def test_failed_screen_tool_test_fails_the_host_stage(self):
        result, stages = self.host_run("ui_screens")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual((stages["host"]["result"], stages["host"]["exit_status"]), ("failed", 9))
        self.assertEqual((self.out / "ui-screens.log").read_text(), "broken\n")

    def test_missing_program_is_not_run(self):
        result, stages = self.invoke("--stages", "rust", path=self.fake_path())
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(stages["rust"]["result"], "not_run")
        self.assertIsNone(stages["rust"]["exit_status"])
        self.assertIn("cargo", result.stderr)

    def test_does_not_fall_back_to_another_revision(self):
        store = gate_store.Store(self.store)
        build = fake_build(self.root / "build")
        key = gate_store.image_key("0" * 40, "ui_oracle", False, self.checkout)
        self.assertTrue(gate_store.put_image(store, key, build))
        result, stages = self.invoke("--store", self.store, "--stages", "compare")
        self.assertIn("No stored ui_oracle image for parent", result.stderr)
        self.assertEqual(stages["baseline"]["result"], "failed")
        self.assertEqual(stages["compare"]["result"], "not_run")

    def test_parent_image_without_reports_is_refused(self):
        key = gate_store.image_key(gate.revision("HEAD"), "default", True, self.checkout)
        gate_store.put_image(gate_store.Store(self.store), key, fake_build(self.root / "build"))
        with patch.dict(os.environ, CRUST_CHECK_BUILD="1"):
            result, stages = self.invoke("--store", self.store, "--stages", "default")
        self.assertIn("firmware-stats.json", result.stderr)
        self.assertEqual(stages["default"]["result"], "not_run")

    def gate(self, **changes):
        args = dict(out=self.out, source=None, store=self.store, publish=None, groups=["files"], machines=None, jobs=1,
                    stages=["default", "stack", "capture"], recheck=0, gdb=None)
        self.out.mkdir(exist_ok=True)
        result = gate.Gate(SimpleNamespace(**{**args, **changes}))
        result.head = result.parent = "3" * 40
        return result

    def passed_run(self):
        run = self.root / "run"
        run.mkdir()
        stages = {}
        for profile, name in (("default", "default-build"), ("ui_oracle", "capture-build")):
            build = fake_build(run / name, firmware_bin=profile.encode())
            stages[profile] = dict(result="passed", artifacts=gate_store.artifacts(build), check_build=True)
        stages["stack"] = dict(result="passed")
        audit = run / "stack-audit"
        chains = audit / "stack/candidate/default/selected-production-chains.json"
        chains.parent.mkdir(parents=True)
        chains.write_text('{"elf_sha256": "e", "routes": {"a": {"total": 5}}}')
        (audit / "sleep-continuations.json").write_text('{"elf": "e", "rows": {}}')
        (audit / "summary.json").write_text('{"elf": "e", "failures": []}')
        (run / "firmware-stats.json").write_text('{"environment": "default", "image": 1, "ram": 2, "flash": 3}')
        (run / "pio.log").write_text("log")
        (run / "summary.json").write_text(json.dumps(dict(result="passed", revision="3" * 40, stages=stages)))
        return run

    def test_published_images_are_the_next_parent(self):
        run = self.passed_run()
        with patch.object(gate_store, "clean_commit"):
            self.gate(publish=run).publish()
            again = self.gate(publish=run)
            again.publish()
        self.assertIn("already stored", again.summary["published"]["default"])
        after = self.gate()
        with patch.dict(os.environ, CRUST_CHECK_BUILD="1"):
            after.baseline()
        self.assertEqual(evidence.stats(after.base / "image"), dict(image=1, ram=2, flash=3))
        self.assertEqual(evidence.stack_totals(after.base / "image"), {"a": 5})
        self.assertEqual((after.base / "capture-build/firmware.bin").read_text(), "ui_oracle")
        self.assertEqual(list(after.summary["baseline"]), ["default", "ui_oracle"])
        self.out = self.root / "unchecked"
        with patch.dict(os.environ), self.assertRaisesRegex(ValueError, "Set CRUST_CHECK_BUILD"):
            os.environ.pop("CRUST_CHECK_BUILD", None)
            self.gate().baseline()

    def test_capture_and_comparison_name_the_machines_only_on_request(self):
        for machines, option in ((None, []), (["x3", "x4"], ["--machines", "x3", "x4"])):
            for groups, script in ((None, "matrix.py"), (["files"], "capture.py")):
                run = self.gate(store=None, groups=groups, machines=machines, identity="i")
                selection = option + (["--groups", "files"] if groups else [])
                self.assertEqual(run.selection(), selection)
                with patch.object(run, "command") as command, patch.object(evidence, "read", return_value={}):
                    run.screens("b", self.out / "x", "log")
                argv = list(map(str, command.call_args.args))
                self.assertIn(script, argv[1])
                self.assertEqual([a for a in argv if a in ("--machines", "x3", "x4")], option)

    def test_publication_refuses_changed_or_partial_runs(self):
        run = self.passed_run()
        summary = evidence.read(run / "summary.json")
        cases = {
            "failed": (dict(summary, result="failed"), "requires successful results"),
            "other revision": (dict(summary, revision="4" * 40), "requires successful results"),
            "no audit": (dict(summary, stages={"default": summary["stages"]["default"]}), "Nothing to publish"),
        }
        with patch.object(gate_store, "clean_commit"):
            for label, (value, message) in cases.items():
                with self.subTest(label):
                    (run / "summary.json").write_text(json.dumps(value))
                    with self.assertRaisesRegex(ValueError, message):
                        self.gate(publish=run).publish()
            (run / "summary.json").write_text(json.dumps(summary))
            (run / "stack-audit/summary.json").write_text('{"elf": "e", "failures": ["over"]}')
            with self.assertRaisesRegex(ValueError, "Stack audit failed"):
                self.gate(publish=run).publish()
            (run / "default-build/firmware.elf").write_text("changed")
            with self.assertRaisesRegex(ValueError, "Snapshot changed"):
                self.gate(publish=run).publish()
        self.assertFalse(self.store.exists())

    def test_images_come_only_from_a_clean_checkout(self):
        checkout = self.root / "git"
        subprocess.run(["git", "init", "-q", checkout], check=True)
        identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]
        subprocess.run(["git", "-C", checkout, *identity, "commit", "-q", "--allow-empty", "-m", "x"], check=True)
        commit = subprocess.check_output(["git", "-C", checkout, "rev-parse", "HEAD"], text=True).strip()
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(checkout)
        gate_store.clean_commit(commit)
        with self.assertRaisesRegex(ValueError, "clean checkout"):
            gate_store.clean_commit("4" * 40)
        Path("new").write_text("")
        with self.assertRaisesRegex(ValueError, "clean checkout"):
            gate_store.clean_commit(commit)

    def test_default_order_and_stop_on_missing_baseline(self):
        result, stages = self.invoke("--store", self.store)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(list(stages), ["baseline", "format", "rust", "idiom", "host", "default",
                                        "ports", "analysis", "stack", "release_stack", "boards", "ui_oracle",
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
        program = path / "python3"
        program.write_text("#!/bin/sh\nexit 0\n")
        program.chmod(0o755)
        with patch.dict(os.environ, PLATFORMIO_CORE_DIR=str(self.root / "core")):
            os.environ.pop("PLATFORMIO_PACKAGES_DIR", None)
            result, stages = self.invoke("--stages", "analysis", "--jobs", "2", path=path)
        self.assertEqual(result.returncode, 0)
        command, = stages["analysis"]["commands"]
        self.assertEqual(command["argv"], ["python3", str(ROOT / "scripts/pio_check.py"), "--jobs", "2",
                                           "--fail-on-defect", "low",
                                           "--fail-on-defect", "medium", "--fail-on-defect", "high"])
        self.assertEqual(command["environment"]["PLATFORMIO_BUILD_DIR"],
                         str((self.checkout / ".pio/check").resolve()))
        self.assertEqual(command["environment"]["PLATFORMIO_PACKAGES_DIR"],
                         str((self.root / "core/cppcheck-packages").resolve()))

    def test_failed_analysis_keeps_explicit_package_cache(self):
        path = self.fake_path()
        program = path / "python3"
        program.write_text('#!/bin/sh\necho "$PLATFORMIO_PACKAGES_DIR"\nexit 17\n')
        program.chmod(0o755)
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

    def heap_stage(self, case, planned, before, after):
        """Run the real heap stage over ordered recordings, without a build or emulator."""
        self.out.mkdir(exist_ok=True)
        args = SimpleNamespace(out=self.out, source=None, jobs=1, groups=None, machines=None,
                               parent="HEAD", stages=["heap"])
        runner = gate.Gate(args)
        runner.base = self.root
        runner.compare = lambda: None
        runner.candidate = lambda: self.root / "after"
        for side, marks in [("before", before), ("after", after)]:
            root = self.root / side
            runs = []
            # A good periodic sample elsewhere must not excuse missing heap events.
            for name, plan, events in [("x3-o0-d0-home", [], []), (case, planned, marks)]:
                directory = root / name / "run"
                directory.mkdir(parents=True, exist_ok=True)
                runs.append(dict(name=name, group=name, artifact_dir=name, no_heap_marks=plan is None,
                                 contract=dict(steps=["heap:" + mark for mark in plan or []]),
                                 screens=[dict(id="page", activity_expected="Page")]))
                console = [dict(t=0, line="Entering activity: Page")]
                if name != case:
                    console.append(dict(t=2, line="[MEM] Free: 20 bytes, Total: 100 bytes, "
                                                 "Min Free: 8 bytes, MaxAlloc: 7 bytes"))
                rows = [dict(t=1, step="mark", name="before-page"), dict(t=3, step="mark", name="after-page")]
                rows.extend(dict(t=4 + i, step="heap", name=mark, free=free, min_free=8, largest=7)
                            for i, (mark, free) in enumerate(events))
                for filename, data in [("console", console), ("run", rows)]:
                    (directory / f"{filename}.jsonl").write_text("\n".join(map(json.dumps, data)))
            (root / "manifest.json").write_text(json.dumps(dict(runs=runs)))
        code = runner.run(["heap"])
        return code, runner.stage

    def test_heap_requires_every_occurrence(self):
        page = ("turn", 900)
        for case, planned, before, after, missing in [
            ("x3-o0-d0-reader", ["turn", "turn"], [page, page], [page], "turn #2"),
            ("x3-o0-d0-reader", ["turn"], [page], [page, page], "turn #2"),
            ("x3-o0-d0-wifi", ["joined"], [("joined", 900)], [], "joined #1"),
            ("x3-o0-d0-wifi", ["joined"], [], [], "joined #1"),
            ("x3-o0-d0-reader", ["turn"], [page, page], [page, page], "turn #2"),
            ("x3-o0-d0-reader", ["turn", "back"], [page, ("back", 50)], [("back", 50), page], "back #1"),
            ("x3-o0-d0-reader", ["turn"], [page], [("turn", None)], "turn #1"),
            ("x3-o0-d0-reader", [], [], [], "page #1"),
            ("x3-o0-d0-reader", None, [page], [], "turn #1"),
        ]:
            with self.subTest(case=case, planned=planned, before=before, after=after):
                code, stage = self.heap_stage(case, planned, before, after)
                self.assertEqual(code, 1, stage)
                self.assertIn(case, stage["reason"])
                self.assertIn(missing, stage["reason"])

    def test_network_repeats_report_both_deltas(self):
        case = "x3-o0-d0-wifi"
        code, stage = self.heap_stage(case, ["joined", "joined"], [("joined", 900), ("joined", 950)],
                                     [("joined", 100), ("joined", 250)])
        self.assertEqual(code, 0, stage)
        self.assertEqual(stage["paired"], 3)
        pairs = evidence.read(self.out / "heap-pairs.json")
        self.assertEqual(pairs[case + "/joined"]["delta"]["internal"]["free"], -800)
        self.assertEqual(pairs[case + "/joined #2"]["delta"]["internal"]["free"], -700)

    def test_no_heap_marks_requires_explicit_entry(self):
        case = "x3-o0-d0-boot"
        code, stage = self.heap_stage(case, None, [], [])
        self.assertEqual(code, 0, stage)
        self.assertEqual(stage["no_heap_marks"], [case])
        self.assertEqual(stage["paired"], 1)

    def test_heap_rejects_lost_or_duplicate_case_and_changed_plan(self):
        case = "x3-o0-d0-wifi"
        joined = [("joined", 900)]
        code, stage = self.heap_stage(case, ["joined"], joined, joined)
        self.assertEqual(code, 0, stage)
        before, after = self.root / "before", self.root / "after"
        manifest = after / "manifest.json"
        home, wifi = evidence.read(manifest)["runs"]
        changed = dict(wifi, contract=dict(steps=["heap:joined", "heap:joined"]))
        sys.path.insert(0, str(ROOT / gate.UI))
        self.addCleanup(sys.path.pop, 0)
        for rows, reason in [([home], "missing joined #1"), ([home, wifi, wifi], "duplicate case"),
                             ([home, changed], "extra joined #2")]:
            with self.subTest(reason=reason):
                manifest.write_text(json.dumps(dict(runs=rows)))
                with self.assertRaisesRegex(ValueError, f"{case}: {reason}"):
                    evidence.heap_pairs(before, after, None)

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
        run = dict(name="case", artifact_dir="case", screens=[dict(id="home", activity_expected="Home")])
        (mark, samples), = evidence.samples(self.root, run, "before")
        self.assertEqual(mark, "home")
        self.assertEqual(samples["internal"], dict(free=20, minimum=8, largest=7))
        self.assertEqual(samples["psram"]["free"], 50)
        with self.assertRaisesRegex(ValueError, "case: home #1 missing psram on after"):
            evidence.pair_marks("case", ["home"], [("home", samples)], [("home", {"internal": samples["internal"]})])


FAKE_CAPTURE = """
import argparse, json, os, pathlib, sys
p = argparse.ArgumentParser()
for name in ("--build", "--emulator-identity", "--gdb", "--out", "--machines", "--orientations", "--dark"):
    p.add_argument(name)
p.add_argument("--groups", nargs="+")
p.add_argument("--themes", type=int, nargs="+")
a = p.parse_args()
here = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(here))
import themes
from contracts import expected_contract
suite = json.loads((here / "screens.json").read_text())
out = pathlib.Path(a.out); out.mkdir()
runs = []
with open(os.environ["CALLS"], "a") as calls:
    for group in themes.variants(suite, a.themes):
        if group["id"] not in a.groups:
            continue
        name = themes.case_name(group, a.machines, int(a.orientations), int(a.dark))
        calls.write(name + "\\n")
        if name == os.environ.get("FAIL"):
            sys.exit(3)
        (out / name / "run").mkdir(parents=True)
        (out / name / "run/console.jsonl").write_text(os.environ.get("CONSOLE", "x"))
        (out / name / "shot.png").write_text(name)
        runs.append(dict(name=name, artifact_dir=name, exit_code=0, host_seconds=1,
            contract=expected_contract(suite, group, a.machines, int(a.orientations), int(a.dark)),
            screens=[dict(id=s["id"], image=name + "/shot.png", pixels_sha256=os.environ.get("PIXELS", "1"))
                     for s in group["screens"]]))
(out / "manifest.json").write_text(json.dumps(dict(schema=2, status="passed", runs=runs, turbo=False)))
"""


class ReferenceWorktreeTests(unittest.TestCase):
    def test_checkout_is_locked_until_its_tool_removes_it(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        repo, parent, other = root / "repo", root / "parent", root / "other"
        env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}

        def run(*args, status=0):
            result = subprocess.run(args, cwd=repo, env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, status, result.stdout + result.stderr)
            return result.stdout + result.stderr

        tool = (sys.executable, ROOT / "scripts/reference_worktree.py")
        repo.mkdir()
        run("git", "init", "-q")
        run("git", "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "one")
        run(*tool, "add", parent, "HEAD", "--reason", "unit X parent")
        self.assertIn("locked reference: unit X parent", run("git", "worktree", "list", "--porcelain"))
        run("git", "worktree", "remove", "--force", parent, status=128)  # What a cleanup does.
        (parent / "notes.txt").write_text("not committed")
        self.assertIn("notes.txt", run(*tool, "remove", parent, status=1))
        self.assertIn("locked", run("git", "worktree", "list", "--porcelain"))
        (parent / "notes.txt").unlink()
        run(*tool, "remove", parent)
        self.assertFalse(parent.exists())
        # A worktree of somebody else, with or without a lock, stays.
        run("git", "worktree", "add", "--detach", other)
        run(*tool, "remove", other, status=1)
        run("git", "worktree", "lock", other)
        run(*tool, "remove", other, status=1)
        self.assertTrue(other.exists())


class StoreTests(unittest.TestCase):
    """The store must miss when any input of a capture differs."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        # A copy of the harness, so that a test can change each file of it.
        self.tree = Path(tmp.name).resolve() / "tree"
        for name in gate_store.harness_files():
            (self.tree / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, self.tree / name)
        (self.tree / "scripts/gate_store.py").write_bytes((ROOT / "scripts/gate_store.py").read_bytes())
        # Keep the real imports of capture.py: contracts.py needs its functions.
        self.capture = self.tree / "test/ui_screens/capture.py"
        fake = FAKE_CAPTURE.replace("\\\\n", "\\n")
        self.capture.write_text(self.capture.read_text().split('if __name__ == ')[0]
                                + "if __name__ == '__main__':\n    exec(" + repr(fake) + ")\n")
        self.root = self.tree.parent
        self.store = gate_store.Store(self.root / "store")
        self.build = fake_build(self.root / "build")
        self.calls = self.root / "calls"
        self.gdb = self.root / "gdb"
        self.gdb.write_text("#!/bin/sh\necho GDB 1\n")
        self.gdb.chmod(0o755)
        self.identity = self.root / "identity.json"
        self.emulator = {}
        for name in ("cli", "qemu", "rom", "wire_plugin", "heap_plugin"):
            path = self.root / name
            path.write_text(name)
            self.emulator |= {name: str(path), name + "_sha256": gate_store.digest(path), name + "_version": "1"}
        self.write_identity()
        self.runs = 0

    def write_identity(self):
        self.identity.write_text(json.dumps(self.emulator))

    def run_store(self, *args, status=0, recheck=0, groups=("files",), **env):
        """Return the case names that the emulator had to capture."""
        self.calls.write_text("")
        self.runs += 1
        self.out = self.root / f"out-{self.runs}"
        selection = ["--machines", "x3", "--orientations", "0", "--dark", "0", "--groups", *groups]
        result = subprocess.run(
            [sys.executable, self.tree / "scripts/gate_store.py", "capture", "--store", self.store.root,
             "--build", self.build, "--emulator-identity", self.identity, "--gdb", self.gdb, "--out", self.out,
             "--recheck", str(recheck), *(args or selection)],
            env=dict(os.environ, CALLS=str(self.calls), **env), capture_output=True, text=True)
        self.assertEqual(result.returncode, status, result.stdout + result.stderr)
        self.stderr = result.stderr
        return self.calls.read_text().split()

    def test_selection_without_machines_captures_x3_only(self):
        rest = ["--orientations", "0", "--dark", "0", "--groups", "files"]
        default = self.run_store(*rest)
        self.assertEqual({name[:2] for name in default}, {"x3"})
        both = self.run_store("--machines", "x3", "x4", *rest)
        # The X3 cases come from the store.
        self.assertEqual(sorted(both), sorted("x4" + name[2:] for name in default))
        self.assertEqual(self.run_store("--cases", "x4-o0-d0-files"), [])

    def test_second_run_uses_the_store_and_gives_the_same_capture(self):
        first = self.run_store()
        self.assertEqual(len(first), 4)  # The plain case and the three theme samples that do not repeat another case.
        before = evidence.read(self.out / "manifest.json")
        self.assertEqual(self.run_store(), [])
        after = evidence.read(self.out / "manifest.json")
        self.assertEqual(after["status"], "passed")
        self.assertEqual([r["source"] for r in after["runs"]], ["store"] * 4)
        for left, right in zip(before["runs"], after["runs"], strict=True):
            self.assertEqual({**left, "source": 0}, {**right, "source": 0})
            self.assertEqual((self.out / right["screens"][0]["image"]).read_text(), right["name"])

    def test_stored_theme_case_without_its_plain_case(self):
        theme, plain = "x3-o0-d0-files-t2", "x3-o0-d0-files"
        everything = self.run_store()
        self.assertIn(theme, everything)
        shutil.rmtree(self.store.root)
        self.assertEqual(self.run_store("--cases", theme), [theme])
        # The plain case brings its theme samples again. The stored one stays.
        self.assertEqual(self.run_store(), everything)
        runs = {r["name"]: r["source"] for r in evidence.read(self.out / "manifest.json")["runs"]}
        self.assertEqual(runs.pop(theme), "store")
        self.assertEqual(set(runs.values()), {"capture"})
        self.assertEqual(self.run_store(), [])

    def test_a_stored_theme_case_that_differs_is_reported(self):
        self.run_store("--cases", "x3-o0-d0-files-t2", PIXELS="wrong")
        self.run_store(status=1, PIXELS="right")
        self.assertIn("x3-o0-d0-files-t2: the stored capture differs from its repeat", self.stderr)

    def test_each_part_of_the_key_misses(self):
        self.run_store("--cases", "x3-o0-d0-display")
        self.assertEqual(self.run_store("--cases", "x3-o0-d0-display"), [])

        def misses(label):
            with self.subTest(label):
                self.assertEqual(self.run_store("--cases", "x3-o0-d0-display"), ["x3-o0-d0-display"])

        for name in gate_store.ARTIFACTS:
            (self.build / name).write_text("other image")
            misses(name)
        for name in ("cli", "qemu", "rom", "heap_plugin"):
            Path(self.emulator[name]).write_text("other " + name)
            self.emulator[name + "_sha256"] = gate_store.digest(Path(self.emulator[name]))
            self.write_identity()
            misses(name)
            self.emulator[name + "_version"] = "2"
            self.write_identity()
            misses(name + " version")
        self.gdb.write_text("#!/bin/sh\necho GDB 2\n")
        misses("gdb")
        # The fonts that fixtures.py puts on the card. It must name each file in one string.
        for name in ("test/text_golden/fonts/NotoSans_14.cpfont.gz", "test/ui_screens/fonts/IndicTest_14.cpfont.gz",
                     "test/ui_screens/fonts/IndicNested_14.cpfont.gz"):
            self.assertIn(name, gate_store.harness_files())
        for name in gate_store.harness_files():
            path = self.tree / name
            if path.suffix == ".py":
                path.write_text(path.read_text() + "\n# changed\n")
            elif path.suffix == ".json":
                path.write_text(path.read_text() + "\n")
            else:
                path.write_bytes(path.read_bytes() + b"\0")
            misses(name)

    def test_wire_plugin_is_not_part_of_the_key(self):
        self.run_store("--cases", "x3-o0-d0-display")
        Path(self.emulator["wire_plugin"]).write_text("compiled on another machine")
        self.emulator["wire_plugin_sha256"] = gate_store.digest(Path(self.emulator["wire_plugin"]))
        self.write_identity()
        self.assertEqual(self.run_store("--cases", "x3-o0-d0-display"), [])

    def assert_no_capture_plugin(self, root):
        """The key omits the wire plugin only while this holds."""
        capture = (root / "test/ui_screens/capture.py").read_text()
        # QEMU loads a plugin only by this option, eink-qemu only with --trace.
        # The identity names the file, so a user of it must name its key.
        for name in gate_store.harness_files():
            if name.endswith((".py", ".json")):
                text = (root / name).read_text()
                found = re.findall(r"""wire_plugin|heap_plugin|wire\.so|libheaptrace|['"=]-plugin|--trace\b|trace-start""",
                                   text)
                self.assertEqual(found, [], name)
        # Each file of the identity that capture.py uses, in full.
        self.assertEqual(set(re.findall(r"identity\[['\"](\w+)['\"]\]", capture)) - {"rom"}, {"cli", "qemu"})

    def test_no_capture_can_load_a_plugin(self):
        self.assert_no_capture_plugin(ROOT)

    def test_plugin_in_capture_fails_the_guard(self):
        source = (ROOT / "test/ui_screens/capture.py").read_text()
        self.capture.write_text(source.replace("--qemu-arg=-trace", "--qemu-arg=-plugin"))
        with self.assertRaisesRegex(AssertionError, "capture.py"):
            self.assert_no_capture_plugin(self.tree)

    def test_fault_tools_are_outside_the_capture_store(self):
        harness = gate_store.harness_files()
        for tool in ("presentation_faults.py", "screenshot_rows.py"):
            name = "test/ui_screens/" + tool
            self.assertNotIn(name, harness)
            self.assertNotRegex((ROOT / name).read_text(), r"\b(gate_store|receipt_store|receipts)\b")

    def test_contract_and_case_are_part_of_the_key(self):
        shared = dict(artifacts={}, harness={})
        value = dict(run=1)
        (self.root / "case").mkdir()
        contract = dict(configs={"settings.json": {"orientation": 0}}, inputs={"a": "1"}, steps=["ready"])
        key = dict(shared, case="x3-o0-d0-files", contract=contract)
        self.store.put("captures", key, {"case": self.root / "case"}, value)
        self.assertEqual(self.store.get("captures", key, self.root / "copy"), value)
        for part, other in (("case", "x4-o0-d0-files"), *(("contract", dict(contract, **change)) for change in (
                dict(configs={"settings.json": {"orientation": 1}}), dict(inputs={"a": "2"}), dict(steps=[])))):
            self.assertIsNone(self.store.get("captures", dict(key, **{part: other}), self.root / "other"), part)

    def test_changed_emulator_file_is_refused(self):
        self.run_store()
        Path(self.emulator["rom"]).write_text("changed on disk")
        self.assertEqual(self.run_store(status=2), [])
        self.assertIn("rom identity mismatch", self.stderr)

    def entry(self):
        path, = self.store.root.glob("captures/*/*")
        return path

    def test_damaged_entries_are_misses_and_are_replaced(self):
        case = ("--cases", "x3-o0-d0-display")
        self.run_store(*case)

        def shot():
            return next((self.entry() / "data").rglob("shot.png"))

        damage = {
            "changed file": lambda: shot().write_text("other"),
            "missing file": lambda: shot().unlink(),
            "extra file": lambda: (self.entry() / "data/extra").write_text(""),
            "no record": lambda: (self.entry() / "entry.json").unlink(),
            "cut record": lambda: (self.entry() / "entry.json").write_text('{"schema": 1'),
            "wrong key": lambda: (self.entry() / "entry.json").write_text(
                (self.entry() / "entry.json").read_text().replace("x3-o0-d0-display", "x4-o0-d0-display")),
        }
        for label, change in damage.items():
            with self.subTest(label):
                change()
                self.assertEqual(self.run_store(*case), ["x3-o0-d0-display"])
                self.assertIn("Ignoring store entry", self.stderr)
                self.assertEqual(self.run_store(*case), [])

    def test_deleting_the_store_only_costs_time(self):
        self.run_store()
        shutil.rmtree(self.store.root)
        self.assertEqual(len(self.run_store()), 4)
        self.assertEqual(self.run_store(), [])

    def test_fresh_repeats_do_not_read_the_store(self):
        case = "x3-o0-d0-display"
        self.run_store("--cases", case)
        for _ in range(2):
            self.assertEqual(self.run_store("--fresh", "--cases", case), [case])
            run, = evidence.read(self.out / "manifest.json")["runs"]
            self.assertEqual(run["source"], "capture")
        self.assertEqual(self.run_store("--cases", case), [])

    def test_failed_capture_is_reported_and_not_stored(self):
        case = "x3-o0-d0-display"
        self.run_store("--cases", case, status=1, FAIL=case)
        manifest = evidence.read(self.out / "manifest.json")
        self.assertEqual((manifest["status"], manifest["runs"]), ("failed", []))
        self.assertIn("exit 3", manifest["error"])
        self.assertEqual(self.run_store("--cases", case), [case])

    def test_unwritable_store_does_not_fail_the_capture(self):
        self.store.root.write_text("not a directory")
        self.assertEqual(len(self.run_store()), 4)
        self.assertIn("Not stored", self.stderr)

    def test_recheck_finds_a_wrong_entry(self):
        case = ("--cases", "x3-o0-d0-display")
        self.run_store(*case, PIXELS="wrong")
        self.assertEqual(self.run_store(*case, recheck=1, PIXELS="wrong"), ["x3-o0-d0-display"])
        self.assertEqual(evidence.read(self.out / "manifest.json")["store"]["rechecked"], ["x3-o0-d0-display"])
        self.run_store(*case, recheck=1, status=1, PIXELS="right")
        self.assertIn("stored capture differs from its repeat", self.stderr)

    def test_radio_cases_are_never_stored(self):
        for group in ("wifi-hold", "hotspot"):
            self.assertEqual(self.run_store(groups=[group]), self.run_store(groups=[group]))
        self.assertFalse((self.store.root / "captures").exists())
        # A screen that starts the radio without being declared.
        case = ("--cases", "x3-o0-d0-display")
        self.run_store(*case, CONSOLE="Entering activity: WifiSelection")
        self.assertEqual(self.run_store(*case), ["x3-o0-d0-display"])

    def test_groups_that_varied_in_step_38_are_refused(self):
        suite = evidence.read(ROOT / "test/ui_screens/screens.json")
        groups = {group["id"]: gate_store.storable(group) for group in suite["groups"]}
        for name in ("clock", "fixture-wifi-forget", "fixture-wifi-save", "fixture-wifi-save-long", "hotspot",
                     "reader-sync", "transfer", "wifi", "wifi-forget-cancel", "wifi-hold", "wifi-populated"):
            self.assertIsNotNone(groups[name], name)
        for name in ("general", "reader", "fixture-upd-ota-1-theme0", "fixture-opds-browse", "koreader"):
            self.assertIsNone(groups[name], name)
        self.assertIsNotNone(gate_store.storable(dict(id="opds-new", screens=[dict(activity="Home")])))

    def test_many_writers_and_a_deleter_never_expose_a_partial_entry(self):
        source = self.root / "source"
        source.mkdir()
        for index in range(40):
            (source / str(index)).write_text(str(index) * 100)
        script = """
import pathlib, sys
sys.path.insert(0, sys.argv[1]); import gate_store, shutil
store = gate_store.Store(sys.argv[2]); role = sys.argv[4]; out = pathlib.Path(sys.argv[5]); out.mkdir()
hits = 0
for turn in range(25):
    if role == "delete":
        for path in store.root.glob("captures/*/*"): shutil.rmtree(path, ignore_errors=True)
        continue
    try:
        store.put("captures", {"case": 1}, {"case": pathlib.Path(sys.argv[3])}, 7)
    except OSError as exc:
        print("busy", exc, file=sys.stderr)
    if store.get("captures", {"case": 1}, out / str(turn)) is not None:
        hits += 1
        files = {p.name: p.read_text() for p in (out / str(turn) / "case").iterdir()}
        assert files == {str(i): str(i) * 100 for i in range(40)}
print(hits)
"""
        processes = [subprocess.Popen([sys.executable, "-c", script, str(ROOT / "scripts"), str(self.store.root),
                                       str(source), role, str(self.root / f"p{index}")],
                                      stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
                     for index, role in enumerate(["write"] * 4 + ["delete"])]
        results = [(*process.communicate(timeout=120), process.returncode) for process in processes]
        for _, stderr, code in results:
            self.assertEqual(code, 0, stderr)
        self.assertGreater(sum(int(out or 0) for out, _, _ in results), 0)

    def test_sparse_files_keep_their_holes_and_digest(self):
        path = self.root / "card.img"
        with path.open("wb") as stream:
            stream.seek(1 << 28)
            stream.write(b"data")
            stream.truncate(1 << 30)
        full = gate_store.content_digest(path)
        gate_store.clone(path, self.root / "copy.img")
        self.assertEqual(gate_store.content_digest(self.root / "copy.img"), full)
        self.assertLess((self.root / "copy.img").stat().st_blocks * 512, 1 << 24)
        with (self.root / "copy.img").open("r+b") as stream:
            stream.seek((1 << 28) + 70000)
            stream.write(b"x")
        self.assertNotEqual(gate_store.content_digest(self.root / "copy.img"), full)

    def test_first_image_of_a_commit_is_kept(self):
        checkout = self.root / "checkout"
        checkout.mkdir()
        key = gate_store.image_key("1" * 40, "ui_oracle", False, checkout)
        self.assertTrue(gate_store.put_image(self.store, key, self.build))
        other = fake_build(self.root / "other", firmware_bin=b"built elsewhere")
        self.assertFalse(gate_store.put_image(self.store, key, other))
        value = self.store.get("images", key, self.root / "image")
        self.assertEqual(value["artifacts"], gate_store.artifacts(self.build))
        for changed in (dict(key, commit="2" * 40), dict(key, profile="default")):
            self.assertIsNone(self.store.get("images", changed, self.root / "none"))
        (checkout / "platformio.local.ini").write_text("[env:ui_oracle]\n")
        self.assertNotEqual(gate_store.image_key("1" * 40, "ui_oracle", False, checkout), key)

    def test_check_build_of_the_screen_image_has_its_own_key(self):
        def get(name, profile="ui_oracle", check=True):
            key, value = gate_store.get_image(self.store, "1" * 40, profile, check, self.root / name)
            return key and key["check_build"], value and value["artifacts"]

        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.root)
        self.assertEqual(get("none"), (None, None))
        plain = fake_build(self.root / "plain", firmware_bin=b"names a folder")
        gate_store.put_image(self.store, gate_store.image_key("1" * 40, "ui_oracle", False), plain)
        # An older step has only the ordinary build.
        self.assertEqual(get("old"), (False, gate_store.artifacts(plain)))
        gate_store.put_image(self.store, gate_store.image_key("1" * 40, "ui_oracle", True), self.build)
        for check in (True, False):
            self.assertEqual(get(f"new-{check}", check=check), (True, gate_store.artifacts(self.build)))
        self.assertEqual(get("default", "default"), (None, None))

    def test_image_that_changes_while_it_is_stored_is_refused(self):
        key = gate_store.image_key("1" * 40, "ui_oracle", False, self.root)
        old = gate_store.artifacts(self.build)
        (self.build / "firmware.elf").write_text("relinked")
        with patch.object(gate_store, "artifacts", return_value=old), \
                self.assertRaisesRegex(ValueError, "changed while"):
            gate_store.put_image(self.store, key, self.build)
        self.assertIsNone(self.store.get("images", key, self.root / "none"))

    def test_default_image_needs_the_check_mode(self):
        key = gate_store.image_key("1" * 40, "default", False, self.root)
        with self.assertRaisesRegex(ValueError, "CRUST_CHECK_BUILD"):
            gate_store.put_image(self.store, key, self.build)

    def test_prune_keeps_recent_entries(self):
        self.run_store("--cases", "x3-o0-d0-display", "x3-o0-d0-files")
        old, new = sorted(self.store.root.glob("captures/*/*"))
        os.utime(old / "entry.json", (0, 0))
        self.assertEqual(self.store.prune(1), 1)
        self.assertEqual(list(self.store.root.glob("captures/*/*")), [new])

    def tool(self, *args, status=0, **kwargs):
        result = subprocess.run([sys.executable, ROOT / "scripts/gate_store.py", *args], cwd=ROOT,
                                capture_output=True, text=True, **kwargs)
        self.assertEqual(result.returncode, status, result.stdout + result.stderr)
        self.stderr = result.stderr
        return result.stdout

    def fill(self, store, case, pixels="1", shot="picture", seconds=1):
        """Store one capture, with a sparse card image."""
        source = Path(tempfile.mkdtemp(dir=self.root))
        (source / "shot.png").write_text(shot)
        with (source / "card.img").open("wb") as stream:
            stream.write(b"boot")
            stream.seek(1 << 28)
            stream.write(b"data")
            stream.truncate(1 << 31)
        run = dict(name=case, host_seconds=seconds, screens=[dict(id="s", pixels_sha256=pixels)])
        key = dict(case=case, artifacts=gate_store.artifacts(self.build))
        store.put("captures", key, {"case": source}, dict(run=run, header=dict(schema=2)))
        return key

    def stores(self):
        return self.store, gate_store.Store(self.root / "other")

    def names(self, store):
        return sorted(name for name, _ in store.entries())

    def test_sync_copies_missing_entries_both_ways(self):
        mine, theirs = self.stores()
        old = self.fill(mine, "a", shot="first")
        os.utime(mine.path("captures", old) / "entry.json", (1000, 1000))
        new = self.fill(theirs, "b")
        self.assertIn("1 entries copied", self.tool("sync", "--store", mine.root, "--to", theirs.root))
        self.assertIn("1 entries copied, 1 already", self.tool("sync", "--store", mine.root, "--from", theirs.root))
        self.assertEqual(self.names(mine), self.names(theirs))
        self.assertEqual(len(self.names(mine)), 2)
        self.assertIn("0 entries copied, 2 already", self.tool("sync", "--store", mine.root, "--to", theirs.root))
        # A copy is a full entry: readable, sparse and as old as its source, so that prune still removes it.
        self.assertEqual(theirs.get("captures", old, self.root / "read")["run"]["name"], "a")
        self.assertEqual((self.root / "read/case/shot.png").read_text(), "first")
        self.assertLess((mine.path("captures", new) / "data/case/card.img").stat().st_blocks * 512, 1 << 24)
        self.tool("sync", "--store", mine.root, "--to", self.root / "third")
        third = gate_store.Store(self.root / "third")
        self.assertEqual((third.path("captures", old) / "entry.json").stat().st_mtime,
                         (mine.path("captures", old) / "entry.json").stat().st_mtime)
        for store in (mine, theirs, third):
            self.assertEqual(list(store.root.glob("tmp/*")), [])

    def test_sync_refuses_other_content_under_the_same_key(self):
        mine, theirs = self.stores()
        key = self.fill(mine, "a", pixels="1", shot="mine")
        self.fill(theirs, "a", pixels="2", shot="theirs")
        self.fill(theirs, "b")
        for _ in range(2):  # The refusal does not stop the other entries, and stays.
            self.tool("sync", "--store", mine.root, "--from", theirs.root, status=1)
            self.assertIn("Refused, other content under the same key", self.stderr)
            self.assertIn(gate_store.key_digest(key), self.stderr)
        self.assertEqual(len(self.names(mine)), 2)
        for store, shot in ((mine, "mine"), (theirs, "theirs")):
            self.assertEqual((store.path("captures", key) / "data/case/shot.png").read_text(), shot)
        # An archive is refused in the same way.
        names = json.dumps([name for name in self.names(theirs) if gate_store.key_digest(key) in name])
        archive = self.root / "one.tar.gz"
        self.tool("export", "--store", theirs.root, "--entries", "-", "--out", archive, input=names)
        self.tool("import", "--store", mine.root, archive, status=1)
        self.assertIn("Refused", self.stderr)
        # An image of the same commit that was built elsewhere.
        image = gate_store.image_key("1" * 40, "ui_oracle", False, self.root)
        gate_store.put_image(mine, image, self.build)
        gate_store.put_image(theirs, image, fake_build(self.root / "elsewhere", firmware_bin=b"other"))
        self.tool("sync", "--store", mine.root, "--from", theirs.root, status=1)
        self.assertIn("images/", self.stderr)

    def test_second_capture_of_one_case_is_not_a_conflict(self):
        mine, theirs = self.stores()
        self.fill(mine, "a", seconds=1)
        self.fill(theirs, "a", seconds=2)
        self.assertIn("0 entries copied, 1 already there, 0 refused",
                      self.tool("sync", "--store", mine.root, "--from", theirs.root))

    def test_incomplete_or_foreign_entries_are_not_imported(self):
        mine, theirs = self.stores()
        for case in "abcd":
            self.fill(theirs, case)
        first, second, third, last = (theirs.root / name for name in self.names(theirs))
        (first / "data/case/shot.png").unlink()  # As when prune runs during the copy.
        (second / "data/case/shot.png").write_text("changed")
        meta = json.loads((third / "entry.json").read_bytes())
        (third / "entry.json").write_text(json.dumps(dict(meta, key=dict(meta["key"], case="z"))))
        self.assertIn("1 entries copied", self.tool("sync", "--store", mine.root, "--from", theirs.root, status=1))
        self.assertEqual(self.stderr.count("Not imported"), 3)
        self.assertEqual(self.names(mine), [last.relative_to(theirs.root).as_posix()])
        # A damaged entry here does not stop the copy of a good one over it.
        (mine.root / self.names(mine)[0] / "entry.json").write_text("{}")
        self.assertIn("1 entries copied", self.tool("sync", "--store", mine.root, "--from", theirs.root, status=1))
        self.assertTrue(json.loads((mine.root / self.names(mine)[0] / "entry.json").read_text()))

    def test_failed_copies_are_reported(self):
        mine, _ = self.stores()
        self.fill(mine, "a")
        (self.root / "bad.tar.gz").write_text("no archive")
        self.tool("import", "--store", mine.root, self.root / "bad.tar.gz", status=1)
        self.tool("import", "--store", mine.root, self.root / "none.tar.gz", status=1)
        self.tool("export", "--store", mine.root, "--entries", "-", "--out", "-", input='["../secret"]', status=1)
        self.tool("sync", "--store", mine.root, "--from=-oProxyCommand=x:/tmp/store", status=1)
        self.tool("sync", "--store", mine.root, "--from", "host:relative", status=1)
        self.assertEqual(len(self.names(mine)), 1)

    def test_sync_over_ssh_runs_this_version_on_the_other_machine(self):
        mine, theirs = self.stores()
        self.fill(mine, "a")
        self.fill(theirs, "b")
        # ssh gives one string to the login shell of the other machine.
        (self.root / "bin").mkdir()
        ssh = self.root / "bin/ssh"
        ssh.write_text("#!/bin/sh\n[ \"$3\" = other-mac ] || exit 255\n"
                       f"ln -sf '{sys.executable}' '{self.root}/bin/python3'\nexec sh -c \"${{4#PATH=*:\\$PATH }}\"\n")
        ssh.chmod(0o755)
        env = dict(os.environ, PATH=f"{self.root / 'bin'}:{os.environ['PATH']}")
        for side in ("--from", "--to"):
            self.assertIn("1 entries copied", self.tool("sync", "--store", mine.root, side,
                                                        f"other-mac:{theirs.root}", env=env))
        self.assertEqual(self.names(mine), self.names(theirs))
        self.tool("sync", "--store", mine.root, "--from", f"offline:{theirs.root}", env=env, status=1)

    def test_export_holds_the_images_and_captures_of_a_parent(self):
        mine, theirs = self.stores()
        self.fill(mine, "a")
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        image = gate_store.image_key(head, "ui_oracle", False, self.root)
        gate_store.put_image(mine, image, self.build)
        wanted = self.names(mine)
        self.build = fake_build(self.root / "unrelated", firmware_bin=b"other")
        self.fill(mine, "a")
        gate_store.put_image(mine, dict(image, commit="2" * 40), self.build)
        archive = self.root / "parent.tar.gz"
        self.assertIn("2 entries", self.tool("export", "--store", mine.root, "--commit", "HEAD", "--out", archive))
        self.assertIn("2 entries copied", self.tool("import", "--store", theirs.root, archive))
        self.assertEqual(self.names(theirs), wanted)
        self.tool("export", "--store", mine.root, "--commit", "HEAD", "--out", archive, status=1)  # It exists.
        self.tool("export", "--store", theirs.root, "--commit", "HEAD^", "--out", self.root / "x", status=1)
        self.assertIn("No stored image", self.stderr)
        self.assertFalse((self.root / "x").exists())

    def test_publish_after_concurrent_deletion(self):
        key = {"case": "race"}
        path = self.store.path("captures", key)
        self.store.put("captures", key, {}, "old")
        exists = Path.exists

        def delete_before_check(target):
            if target == path:
                shutil.rmtree(target)  # The first rename has already failed.
            return exists(target)

        with patch.object(Path, "exists", delete_before_check):
            self.assertTrue(self.store.put("captures", key, {}, "new"))
        self.assertTrue(self.store.valid(path, key))
        self.assertEqual(self.store.meta(path, key)["value"], "new")

    def test_publish_permission_error(self):
        with patch.object(Path, "rename", side_effect=PermissionError), self.assertRaises(PermissionError):
            self.store.put("captures", {"case": "denied"}, {}, "new")

    def test_sync_while_others_write_and_delete(self):
        mine, theirs = self.stores()
        for case in "abcdefgh":
            self.fill(theirs, case)
        script = """
import shutil, sys, time
sys.path.insert(0, sys.argv[1])
import gate_store
store = gate_store.Store(sys.argv[2])
end = time.monotonic() + 3
while time.monotonic() < end:
    for path in store.root.glob("captures/??/*"):
        shutil.rmtree(path, ignore_errors=True)
        time.sleep(0.05)
"""
        deleter = subprocess.Popen([sys.executable, "-c", script, str(ROOT / "scripts"), str(mine.root)])
        while deleter.poll() is None:
            # Two copies at once, into a store that loses its entries.
            copies = [subprocess.Popen([sys.executable, ROOT / "scripts/gate_store.py", "sync", "--store", mine.root,
                                        "--from", theirs.root], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                       text=True) for _ in range(2)]
            for copy in copies:
                stdout, stderr = copy.communicate(timeout=60)
                self.assertEqual(copy.returncode, 0, stdout + stderr)
        self.assertEqual(deleter.returncode, 0)
        self.tool("sync", "--store", mine.root, "--from", theirs.root)
        self.assertEqual(self.names(mine), self.names(theirs))
        for name, meta in mine.entries():
            self.assertTrue(mine.valid(mine.root / name, meta["key"]))


if __name__ == "__main__":
    unittest.main()
