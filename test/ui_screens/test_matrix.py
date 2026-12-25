"""Check the documented matrix and exercise failures without a PlatformIO build."""
import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

import core_set
import matrix
import presentation_faults
import screenshot_rows
import select_cases
from capture import DEFAULT_MACHINES, HERE, MACHINES
from contracts import declared_cases


class MatrixTests(unittest.TestCase):
    def test_readme_matrix_counts(self):
        suite = json.loads((HERE / 'screens.json').read_text())
        fixtures = sum(g['id'].startswith('fixture-') for g in suite['groups'])
        rows, sample, expanded = [], [], []
        for machines in (DEFAULT_MACHINES, MACHINES):
            cases = declared_cases(suite, {'machines': machines})
            portrait = sum(orientation == 0 for _, _, orientation, _ in cases.values())
            shots = sum(len(group['screens']) for group, *_ in cases.values())
            rows.append(f'| {portrait:,} | {len(cases):,} | {shots:,} |')
            sample.append(sum('theme' in group for group, *_ in cases.values()))
            expanded.append(len(declared_cases(suite, {'machines': machines, 'themes': list(range(5))})))
        x3_groups = {group['id'] for group, *_ in declared_cases(suite, {'machines': DEFAULT_MACHINES}).values()}
        index = select_cases.inventory()
        plans = [('Inventory, all of it under `--full`', set().union(*index.values()))]
        plans += [(title, json.loads((HERE / file).read_text())) for title, file in
                  [('Guards, in every plan', 'guards.json'), ('Core set', 'core_set.json'), ('Lane set', 'lane_set.json')]]
        planned = [f'| {title} | ' + ' | '.join(f'{len(core_set.on(names["cases"] if "cases" in names else names, m)):,}'
                                               for m in (DEFAULT_MACHINES, MACHINES)) + ' |' for title, names in plans]
        faults, shots = ([sum(1 for _ in cases(m)) for m in (DEFAULT_MACHINES, MACHINES)]
                         for cases in (presentation_faults.cases, screenshot_rows.cases))
        readme = ' '.join((HERE / 'README.md').read_text().split())
        for phrase in [f"current suite has {len(suite['groups']):,} groups, and {len(x3_groups):,} of them have an X3 case",
                       f'| X3 (default) {rows[0]} | X3 and X4 {rows[1]}', *planned,
                       f'the {fixtures:,} `fixture-*` groups',
                       f'default run adds {sample[0]:,} cases', f'With both machines it adds {sample[1]:,}.',
                       f'requests {expanded[0]:,} runs, or {expanded[1]:,} with both machines',
                       *(f'There are {x3} runs on X3. The {both} runs on both machines' for x3, both in (faults, shots))]:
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

    def test_x3_shards_by_default_and_x4_on_request(self):
        for option, shards in [([], ['x3-d0', 'x3-d1']),
                               (['--machines', 'x4', 'x3'], ['x3-d0', 'x3-d1', 'x4-d0', 'x4-d1'])]:
            with tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp) / 'out'
                args = ['matrix.py', '--build', tmp, '--out', str(out), '--emulator-identity', 'identity.json', *option]

                def capture(command, **kwargs):
                    root = Path(command[command.index('--out') + 1])
                    root.mkdir()
                    machine, dark = (command[command.index(name) + 1] for name in ('--machines', '--dark'))
                    run = dict(name=f'{machine}-o0-d{dark}-home', artifact_dir='.', screens=[], host_seconds=1)
                    (root / 'manifest.json').write_text(json.dumps(dict(status='passed', runs=[run])))
                    return subprocess.CompletedProcess(command, 0)

                with patch.object(sys, 'argv', args), patch.object(subprocess, 'run', capture), \
                        redirect_stdout(io.StringIO()), self.assertRaises(SystemExit) as stop:
                    matrix.main()
                self.assertEqual(stop.exception.code, 0)
                manifest = json.loads((out / 'manifest.json').read_text())
                self.assertEqual([shard['name'] for shard in manifest['shards']], shards)
                self.assertEqual(len(manifest['runs']), len(shards))


if __name__ == '__main__':
    unittest.main()
