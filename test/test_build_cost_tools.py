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


def program(path, text):
    path.write_text(text)
    path.chmod(0o755)
    return path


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


if __name__ == "__main__":
    unittest.main()
