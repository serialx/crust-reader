"""Check the documented matrix and exercise failures without a PlatformIO build."""
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import matrix
from capture import HERE
from contracts import declared_cases


class MatrixTests(unittest.TestCase):
    def test_readme_matrix_counts(self):
        suite = json.loads((HERE / 'screens.json').read_text())
        cases = declared_cases(suite)
        fixtures = sum(g['id'].startswith('fixture-') for g in suite['groups'])
        portrait = sum(orientation == 0 for _, _, orientation, _ in cases.values())
        shots = sum(len(group['screens']) for group, *_ in cases.values())
        sample = sum('theme' in group for group, *_ in cases.values())
        expanded = declared_cases(suite, {'themes': list(range(5))})
        readme = ' '.join((HERE / 'README.md').read_text().split())
        for phrase in [f"current suite has {len(suite['groups']):,} groups",
                       f'default matrix has {portrait:,} board and polarity cases',
                       f'{len(cases):,} runs and {shots:,} screenshots',
                       f'the {fixtures:,} `fixture-*` groups',
                       f'default run adds {sample:,} cases',
                       f'Without a group filter it requests {len(expanded):,} runs']:
            with self.subTest(phrase=phrase):
                self.assertTrue(phrase in readme, 'Update the matrix counts in README.md')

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
