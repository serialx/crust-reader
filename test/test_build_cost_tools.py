"""Host tests for the tools that make builds and checks cheaper. No PlatformIO."""
import os
from pathlib import Path
import re
import resource
import signal
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import pio_check


def program(path, text):
    path.write_text(text)
    path.chmod(0o755)
    return path


class Directory(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()


class CrashReport(unittest.TestCase):
    def run_child(self, code):
        return subprocess.run([sys.executable, ROOT / "test/no_crash_report.py", sys.executable, "-c", code],
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def test_exit_status_and_signal_are_kept(self):
        self.assertEqual(self.run_child("raise SystemExit(17)").returncode, 17)
        crash = "import os, signal; signal.signal(signal.SIGABRT, signal.SIG_DFL); os.abort()"
        self.assertEqual(self.run_child(crash).returncode, -signal.SIGABRT)

    @unittest.skipUnless(sys.platform == "linux", "Linux core limit")
    def test_linux_children_do_not_start_the_core_helper(self):
        if resource.getrlimit(resource.RLIMIT_CORE)[1] == 0:
            self.skipTest("the hard core limit is 0")
        result = self.run_child("import resource; print(resource.getrlimit(resource.RLIMIT_CORE)[0])")
        self.assertEqual(result.stdout, "1\n")

    @unittest.skipUnless(sys.platform == "darwin", "macOS exception port")
    def test_macos_children_have_no_crash_port(self):
        code = """
import ctypes
libc = ctypes.CDLL(None)
task = ctypes.c_uint32.in_dll(libc, "mach_task_self_")
masks, ports, behaviors, flavors = ((ctypes.c_uint32 * 32)() for _ in range(4))
count = ctypes.c_uint32(32)
assert not libc.task_get_exception_ports(task, 1 << 13, masks, ctypes.byref(count), ports, behaviors, flavors)
print(any(ports[:count.value]))
"""
        self.assertEqual(self.run_child(code).stdout, "False\n")


class Analysis(Directory):
    class Tool:
        def __init__(self, finding=False, bad=False):
            self._bad_input, self._defects, self.finding, self.bad = False, [], finding, bad

        def execute_check_cmd(self, command):
            work = Path(command[1].split("=", 1)[1])
            self.reused = (work / "x.a1").exists()
            finding = '<error id="uninitvar"/>' if self.finding else ""
            (work / "x.a1").write_text(f'<analyzerinfo hash="1">{finding}</analyzerinfo>')
            for name in ("x.s1", "checkers.txt", "files.txt"):  # cppcheck 2.20 writes these too.
                (work / name).write_text(str(work))
            self._bad_input = self.bad
            if self.finding:
                self._defects.append("uninitvar")

    def analyse(self, key="key", **options):
        tool = self.Tool(**options)
        pio_check.analyse(tool, ["cppcheck", "x.cpp"], self.root / "cache", key)
        self.assertEqual([p for p in (self.root / "cache").iterdir() if p.name.startswith("run-")], [])
        return tool.reused

    def test_a_clean_result_is_reused(self):
        self.assertFalse(self.analyse())
        self.assertTrue(self.analyse())
        self.assertFalse(self.analyse(key="other"))

    def test_a_finding_or_failed_run_is_never_stored(self):
        for options in (dict(finding=True), dict(bad=True)):
            self.assertFalse(self.analyse(key=str(options), **options))
            self.assertFalse(self.analyse(key=str(options), **options))

    def test_incomplete_or_empty_results_are_not_clean(self):
        self.assertFalse(pio_check.is_clean({}))
        self.assertFalse(pio_check.is_clean({"x.a1": b"<analyzerinfo>"}))
        self.assertTrue(pio_check.is_clean({"x.a1": b"<analyzerinfo></analyzerinfo>"}))

    def test_key_follows_options_includes_and_not_the_checkout(self):
        def key(checkout, option="-DA", include="src", fixed="binary"):
            project = self.root / checkout
            project.mkdir(exist_ok=True)
            includes = self.root / "includes"
            includes.write_text(f"{project}/{include}")
            return pio_check.entry_key(["cppcheck", option, f"--includes-file={includes}", f'"{project}/src/x.cpp"'],
                                       project, project / "src/x.cpp", fixed)

        self.assertEqual(key("one"), key("two"))
        others = {key("one", option="-DB"), key("one", include="lib"), key("one", fixed="newer")}
        self.assertEqual(len(others | {key("one")}), 4)

    def test_removed_suppression_changes_the_fixed_part(self):
        source = self.root / "src/x.cpp"
        source.parent.mkdir()
        source.write_text("// cppcheck-suppress uninitvar\nint x;\n")
        before = pio_check.suppressions(self.root)
        source.write_text("int x;\n")
        self.assertNotEqual(pio_check.suppressions(self.root), before)


if __name__ == "__main__":
    unittest.main()
