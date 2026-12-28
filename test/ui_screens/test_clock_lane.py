"""The clock script must use the wrapper belonging to its own kit."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class ClockLane(unittest.TestCase):
    def test_missing_gdb_wrapper(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            script = root / 'kit/clock/net.py'
            script.parent.mkdir(parents=True)
            shutil.copyfile(Path(__file__).parent / 'lane_kit/clock/net.py', script)
            result = subprocess.run([sys.executable, script], text=True, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(f"Missing clock GDB wrapper {root / 'keep/gdb-wrapper'}", result.stderr)
            self.assertIn('--gdb', result.stderr)
