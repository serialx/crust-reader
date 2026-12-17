"""Exercise matrix failures without touching a PlatformIO build."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import matrix


class MatrixTests(unittest.TestCase):
    def test_removed_build_stops_queued_shards_and_identifies_the_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            build = Path(tmp) / 'ui_oracle'
            build.mkdir()
            args = ['matrix.py', '--build', str(build), '--out', str(Path(tmp) / 'out'),
                    '--emulator-identity', 'identity.json', '--jobs', '1']

            def cleanup(command, **kwargs):
                if build.exists():
                    build.rename(build.with_name('removed'))
                return subprocess.CompletedProcess(command, 3)

            with patch.object(sys, 'argv', args), patch.object(subprocess, 'run', cleanup):
                with self.assertRaises(SystemExit) as error:
                    matrix.main()
            self.assertIn(str(build), str(error.exception))
            self.assertIn('PlatformIO', str(error.exception))
            self.assertEqual([p.name for p in (Path(tmp) / 'out').glob('*.log')], ['x3-d0.log'])
