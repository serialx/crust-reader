"""Host tests for planning and the three integration regression witnesses."""
import hashlib
import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stdout
from functools import partial
from unittest.mock import patch

import core_set
import guard_pair
import opds_download
import select_cases as plan
import themes


# The rules of a plan do not depend on the machines. These tests take every case.
select_both = partial(plan.select, machines=plan.MACHINES)


class SelectionTests(unittest.TestCase):
    def setUp(self):
        self.index = plan.inventory()
        self.all = set().union(*self.index.values())
        self.guards = json.loads((plan.HERE / 'guards.json').read_text())

    def test_fixed_actions_and_inventory(self):
        self.assertEqual(len(self.guards), 53 + len(plan.plugin_service.CASES) + len(plan.sync_lane.CASES))
        service = {f'service/x3-o0-d0-{case}': desc for case, desc in plan.plugin_service.CASES.items()}
        self.assertEqual({n: self.guards.get(n) for n in self.index['service/']}, service)
        self.assertTrue(all(plan.runner(n) == 'plugin_service.py' for n in service))
        self.assertTrue(all(self.guards.values()))
        self.assertEqual(self.index['sync/'], {'sync/x3-o0-d0-' + case for case in plan.sync_lane.CASES})
        for name in self.index['sync/']:
            self.assertIn(name, self.guards)
            self.assertEqual(plan.runner(name), 'sync_lane.py')
        self.assertTrue(self.guards.keys() <= self.all)
        # The 2,409 distinct stock cases plus 41 X3 groups in both polarities.
        self.assertEqual(len([n for n in self.all if '/' not in n]), 2409 + 2 * 41)
        self.assertEqual(self.index['reader-index-failed'],
                         {'x3-o0-d0-reader-index-failed', 'x3-o0-d1-reader-index-failed'})
        for family, count in [('launch/', 150), ('complete/', 4), ('update/', 312), ('sleep/', 153), ('wake/', 216)]:
            self.assertEqual(len(self.index[family]), count)
        self.assertIn('x3-o0-d0-fixture-upd-ota-2-theme2', self.all)
        self.assertNotIn('x4-o0-d0-fixture-upd-ota-2-theme2', self.all)
        self.assertFalse(any(n.endswith('-theme2') for n in self.index['update/']))
        for orientation in range(4):
            self.assertTrue(any(f'-o{orientation}-' in n for n in self.guards))
        for theme in (0, 2, 3, 4):
            self.assertTrue(any(n.endswith(f'-t{theme}') for n in self.guards))
        # The ordinary reader case starts with theme 1 and carries the theme probes.
        self.assertIn('x3-o3-d1-reader', self.guards)
        self.assertEqual(themes.initial({'id': 'reader'}), 1)

    def test_daily_cards_follow_home_and_overlay(self):
        paths = ['home_text.rs', 'home/bands.rs', 'home/bands/art.rs', 'home_thumbnail.rs',
                 'sleep_device/bands/overlay.rs']
        maps = [plan.mapped_groups(json.loads((plan.HERE / 'coverage.json').read_text()))]
        daily = {name for name in self.all if '-sleep-daily-' in name}
        self.assertEqual(len(daily), 8)
        for path in paths:
            with self.subTest(path=path):
                mode, why, parts, _ = plan.select({'rust/crates/xp-ffi/src/app/' + path}, maps, 55)
                self.assertEqual(mode, 'cases', why)
                self.assertTrue(daily <= set(parts['reachable']))

    def test_maps_are_additive_with_callers_and_supplements(self):
        maps = [{'source': ['files']}, {'source': ['opds']}]
        mode, _, parts, partial = select_both({'source', 'other'}, maps, 12, ['other=clock'], ['custom/'])
        self.assertEqual(mode, 'cases')
        self.assertFalse(partial)
        reached = set(parts['reachable'])
        for group in ['files', 'opds', 'opds/', 'clock', 'clock/', 'custom/', 'rename/']:
            self.assertTrue(self.index[group] - self.guards.keys() <= reached)
        with self.assertRaises(ValueError):
            select_both({'source'}, maps, 12, ['source=typo'])

    def test_review_cannot_remove_mapped_cases(self):
        mode, _, parts, _ = select_both({'docs', 'source'}, [{'source': ['files']}, {}], 3,
                                        ['docs=none', 'source=none'])
        self.assertEqual(mode, 'cases')
        self.assertTrue(self.index['files'] - self.guards.keys() <= set(parts['reachable']))

    def test_unknown_reach_runs_the_core_set(self):
        core = json.loads(core_set.CORE.read_text())
        lanes = json.loads(core_set.LANES.read_text())['cases']
        step = core['step'] + 1
        for maps, reason in [([{}, {}], 'unknown reach'), ([None, {'f': []}], 'coverage map unavailable'),
                             ([{'f': ['obsolete']}, {}], 'unavailable group: obsolete'),
                             ([{'f': ['*', 'clock']}, {}], 'shared inputs')]:
            with self.subTest(reason=reason):
                mode, why, parts, partial = select_both({'f'}, maps, step)
                self.assertEqual(mode, 'core')
                self.assertIn(reason, why)
                names = [n for part in parts.values() for n in part]
                self.assertEqual(len(names), len(set(names)))
                self.assertTrue(set(core['cases']) | lanes.keys() | self.guards.keys() <= set(names))
                self.assertEqual(set(parts['lane']), lanes.keys() - self.guards.keys())
                self.assertTrue({n for n in self.all if plan.bucket(n) == step % 8} <= set(names))
                self.assertLess(len(names), len(self.all))
        # Each group of a changed file that runs only in part is reported, with its supplements.
        for group in ('clock', 'clock/'):
            self.assertEqual(partial[group], (len(self.index[group] & set(names)), len(self.index[group]), True))
        self.assertFalse(partial['wake/'][2])
        self.assertNotIn('files', partial)

    def test_core_plan_runs_named_groups_completely(self):
        step = json.loads(core_set.CORE.read_text())['step']
        maps = [{'wifi.rs': ['wifi', 'files'], 'shared': ['*']}, {}]
        changed = {'wifi.rs', 'shared'}
        for named in (dict(reviews=['wifi.rs=wifi']), dict(include=['wifi'])):
            _, _, parts, partial = select_both(changed, maps, step, **named)
            names = {n for part in parts.values() for n in part}
            self.assertTrue((self.index['wifi'] | self.index['opds/']) <= names)
            self.assertNotIn('wifi', partial)
            self.assertIn('files', partial)
            self.assertTrue(self.index['files'] - names)
        # Without the shared file the mapped groups run completely, as before.
        mode, _, parts, partial = select_both({'wifi.rs'}, maps, step)
        self.assertEqual((mode, partial), ('cases', {}))
        self.assertTrue(self.index['wifi'] | self.index['files'] <= {n for p in parts.values() for n in p})

    def test_forced_full_is_the_real_matrix(self):
        for maps in ([{'f': ['files']}, {}], [{}, {}], [None, {}]):
            mode, why, parts, partial = select_both({'f'}, maps, 3, full='RC')
            self.assertEqual((mode, why, partial), ('full', 'RC', {}))
            self.assertEqual(set(parts['reachable']) | set(parts['guard']), self.all.union(core_set.SD_LIST_GUARDS))
            self.assertFalse(parts['slice'] or parts['core'] or parts['lane'])

    def test_old_core_set_is_refused_but_full_still_works(self):
        step = json.loads(core_set.CORE.read_text())['step'] + core_set.MAX_AGE + 1
        with self.assertRaisesRegex(ValueError, 'core set refused: derived at step .*--full REASON'):
            select_both({'f'}, [{}, {}], step)
        step = json.loads(core_set.LANES.read_text())['step'] + core_set.MAX_AGE + 1
        with patch.object(core_set, 'load', return_value=[]), \
                self.assertRaisesRegex(ValueError, 'lane set refused: derived at step .*--full REASON'):
            select_both({'f'}, [{}, {}], step)
        self.assertEqual(select_both({'f'}, [{}, {}], step, full='RC')[0], 'full')

    def test_rotation_exactly_once_in_eight_steps(self):
        seen = set()
        for step in range(35, 43):
            mode, reason, parts, partial = select_both(set(), [{}, {}], step)
            self.assertEqual((mode, reason, partial), ('cases', '', {}))
            self.assertEqual(parts['guard'], sorted(self.guards))
            self.assertFalse(parts['reachable'])
            self.assertFalse(seen.intersection(parts['slice']))
            expected = sorted(n for n in self.all - self.guards.keys()
                              if int(hashlib.sha256(n.encode()).hexdigest(), 16) % 8 == step % 8)
            self.assertEqual(parts['slice'], expected)
            seen.update(parts['slice'])
        self.assertEqual(seen, self.all - self.guards.keys())

    def test_plan_names_the_runner_of_each_prefixed_case(self):
        step = json.loads(core_set.CORE.read_text())['step']
        out = io.StringIO()
        with patch.object(sys, 'argv', ['select_cases.py', 'HEAD', 'HEAD', str(step), '--include', 'opds/',
                                        '--machines', 'x3', 'x4']), \
                patch.object(plan, 'git', side_effect=lambda command, *_: 'f\0' if command == 'diff' else '{}'), \
                patch.object(plan, 'coverage', return_value={}), redirect_stdout(out):
            plan.main()
        toasts = '# In every step also run on the candidate: plugin_toast.py --machines x3 x4 --cases '
        self.assertEqual(out.getvalue().splitlines()[-1],
                         toasts + 'sleep-xtc-gray sleep-xtc-gray-font sleep-xtc-gray-full')
        self.assertTrue(out.getvalue().splitlines()[-3].endswith(': picture_recovery.py --machines x3 x4'))
        self.assertTrue(out.getvalue().splitlines()[-2].endswith(': presentation_faults.py --machines x3 x4'))
        self.assertEqual(out.getvalue().splitlines()[-4].partition(': ')[2].split(),
                         ['guard_pair.py', *plan.guard_pair.BARS])
        self.assertFalse(self.all.intersection(plan.guard_pair.BARS))
        script, left, seen = None, 0, {}
        for line in out.getvalue().splitlines():
            if line.startswith('# runner: '):
                self.assertEqual(left, 0)
                script, _, count = line.removeprefix('# runner: ').partition(' for the next ')
                left = int(count)
            elif not line.startswith(('#', '[', 'core ')):
                seen[line] = script if left else 'capture.py'
                left = max(left - 1, 0)
        self.assertEqual(seen, {name: plan.runner(name) for name in seen})
        self.assertTrue(json.loads(core_set.LANES.read_text())['cases'].keys() <= seen.keys())
        for name, script in [('opds/x3-o0-d0-sign-in', 'opds_download.py'), ('opds/x3-o0-d0-search', plan.KIT),
                             ('web/x3-transfer-abort-chunk', 'guard_pair.py'), ('wake/x3-o0-d0-vcom0', plan.KIT),
                             ('x3-o0-d0-files', 'capture.py')]:
            self.assertEqual(plan.runner(name), script)

    def test_default_plan_has_no_x4_case_and_the_option_brings_them_back(self):
        step = json.loads(core_set.CORE.read_text())['step']
        for mode, maps, options in [('cases', [{'f': ['files']}, {}], {}), ('core', [{}, {}], {}),
                                    ('full', [{}, {}], dict(full='RC'))]:
            with self.subTest(mode=mode):
                found, _, default, _ = plan.select({'f'}, maps, step, **options)
                _, _, both, _ = select_both({'f'}, maps, step, **options)
                self.assertEqual(found, mode)
                names = {n for part in default.values() for n in part}
                self.assertTrue(names)
                self.assertFalse([n for n in names if 'x4-' in n])
                # The same plan, less X4: each section keeps its X3 cases.
                self.assertEqual(default, {k: [n for n in v if 'x3-' in n] for k, v in both.items()})
                self.assertTrue({n for n in self.guards if 'x4-' in n} <= {n for part in both.values() for n in part})
        # The last mode is full, so nothing of X3 or X4 is missing.
        complete = self.all.union(core_set.SD_LIST_GUARDS)
        self.assertEqual(names, core_set.on(complete, ['x3']))
        self.assertEqual({n for part in both.values() for n in part}, complete)

    def test_group_without_an_x3_case_is_reported(self):
        maps = [{'f': ['sleep-png-x4', 'files']}, {}]
        _, _, parts, partial = plan.select({'f'}, maps, 3)
        self.assertEqual(partial, {'sleep-png-x4': (0, 0, True)})
        self.assertIn('x3-o0-d1-files', parts['reachable'])
        self.assertEqual(select_both({'f'}, maps, 3)[3], {})
        with self.assertRaisesRegex(ValueError, 'no case on x3: .*sleep-png-x4.*--machines'):
            plan.select({'f'}, maps, 3, include=['sleep-png-x4'])

    def test_default_plan_names_the_option(self):
        out = io.StringIO()
        with patch.object(sys, 'argv', ['select_cases.py', 'HEAD', 'HEAD', '46']), \
                patch.object(plan, 'git', side_effect=lambda command, *_: '' if command == 'diff' else '{}'), \
                patch.object(plan, 'coverage', return_value={}), redirect_stdout(out):
            plan.main()
        lines = out.getvalue().splitlines()
        self.assertEqual(lines[0], '# Cases of x3 only. Use --machines x3 x4 for both.')
        self.assertFalse([line for line in lines[1:] if 'x4' in line])

    def test_cli_failures(self):
        for rev, step in [('no-such-cut2-revision', '1'), ('HEAD', '-1'), ('HEAD', 'oops')]:
            result = subprocess.run([sys.executable, '-B', plan.__file__, rev, 'HEAD', step],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertFalse(result.stdout)
            self.assertIn('error:', result.stderr)

    def test_timeout_confirm(self):
        suite = json.loads((plan.HERE / 'screens.json').read_text())
        for board, down, up in [('x3', 31, 25), ('x4', 25, 31)]:
            for key, expected in [('up', up), ('down', down)]:
                case = f'timeout/{board}-o0-d0-{key}'
                self.assertIn(case, self.guards)
                settings, _, steps = guard_pair.steps(case, suite)
                self.assertEqual(settings['sleepTimeoutMinutes'], 30)
                self.assertEqual(steps[-7:-3], ['press:' + key, 'wait-quiet:1', 'shot:changed', 'press:confirm'])
                self.assertEqual(guard_pair.TIMEOUT[board, key], expected)

    def test_opds_extra_confirm_refreshes_fail_even_when_details_match(self):
        self.assertIn('opds/x3-o0-d0-book', self.guards)
        args = ['opds_download.py', '--build', '.', '--emulator-identity', str(plan.HERE / 'guards.json'),
                '--out', '.', '--machines', 'x3', '--dark', '0', '--cases', 'book']
        identity = dict(cli='cli', qemu='qemu', cli_sha256='hash', qemu_sha256='hash')
        with patch.object(sys, 'argv', args), patch.object(opds_download.json, 'loads', return_value=identity), \
                patch.object(opds_download.capture, 'sha', return_value='hash'), \
                patch.object(opds_download, 'run', side_effect=[(2, 3), (2, 5)]):
            self.assertEqual(opds_download.main(), 0)
            self.assertEqual(opds_download.main(), 1)

    def test_wake_order_preserves_sector_and_sequence(self):
        self.assertIn('wake/x4-o0-d0-auto-xtc', self.guards)
        # Step 35. Same final files, state written at sector 3914 vs 3722.
        state = 'sdbus_command @sd-bus CMD24 arg 0x00000f4a\n'
        progress = 'sdbus_command @sd-bus CMD24 arg 0x00000d8a\n'
        resets = 'sdbus_command @sd-bus CMD00 arg 0x00000000\n' * 2
        before = guard_pair.sd_commands(resets + state + progress)
        self.assertNotEqual(before, guard_pair.sd_commands(resets + progress + state))
        self.assertNotEqual(before, guard_pair.sd_commands(resets + state.replace('f4a', 'e8a') + progress))
        with self.assertRaises(ValueError):
            guard_pair.sd_commands('missing')


if __name__ == '__main__':
    unittest.main()
