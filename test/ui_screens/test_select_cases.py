"""Host tests for planning and the three integration regression witnesses."""
import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from functools import partial
from pathlib import Path
from unittest.mock import patch

import core_set
import guard_pair
import opds_download
import select_cases as plan
import themes


# The rules of a plan do not depend on the machines. These tests take every case.
select_both = partial(plan.select, machines=plan.MACHINES)
STEP = json.loads(core_set.CORE.read_text())['step']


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
        for family, count in [('launch/', 150), ('complete/', 4), ('update/', 312), ('sleep/', 153), ('wake/', 214)]:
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

    def test_wake_keeps_both_polarities_and_all_x4_cases(self):
        names = {n for n in self.index['wake/'] if n.endswith(('-mode7', '-overlay-missing'))}
        expected = {f'wake/x4-o0-d{dark}-{action}' for dark in (0, 1) for action in ('mode7', 'overlay-missing')}
        self.assertEqual(names, expected | {'wake/x3-o0-d0-overlay-missing', 'wake/x3-o0-d1-mode7'})

    def test_release_sd_font_list_keeps_the_stock_chapters_and_one_extra_xtc_run(self):
        release = plan.release_sd_ui(core_set.suite())
        self.assertEqual(len(set(release['cases'])), 115)
        self.assertEqual(len(release['cases']), 115)
        self.assertEqual([n for n in release['cases'] if n.endswith('-chapters-sd-ui-font')],
                         ['sdui/x3-o0-d0-xtc-chapters-sd-ui-font'])
        for group in ('chapters-sd-ui-font', 'xtc-chapters-sd-ui-font'):
            self.assertTrue({f'x3-o0-d{d}-{group}' for d in (0, 1)} <= self.index[group])
        for group in release['groups']:
            self.assertEqual(group['settings']['uiFontFamilyName'], 'NotoSans')
            self.assertIn('sd-ui-font', group['fixture'].split('+'))

    def test_fixed_parts_even_for_a_known_map(self):
        for maps, reason in [([{'f': ['files']}], 'step'), ([{}], 'unknown reach'),
                             ([None], 'coverage map unavailable'), ([{'f': ['obsolete']}], 'unavailable group'),
                             ([{'f': ['*', 'clock']}], 'shared inputs')]:
            with self.subTest(reason=reason):
                mode, why, parts, _ = plan.select({'f'}, maps, STEP)
                self.assertEqual(mode, 'core')
                self.assertIn(reason, why)
                self.assertEqual(list(parts), ['guard', 'core', 'lane', 'paired', 'wanted', 'cover'])
                self.assertEqual(set(parts['guard']), core_set.on(self.guards, ['x3']))
                self.assertEqual(len(parts['paired']), 33)
                names = [n for part in parts.values() for n in part]
                self.assertEqual(len(names), len(set(names)))
                fixed = set(self.guards).union(json.loads(core_set.CORE.read_text())['cases'],
                                               json.loads(core_set.LANES.read_text())['cases'], plan.exercise.CASES)
                self.assertEqual(set(names), core_set.on(fixed, ['x3']))
                self.assertTrue(core_set.on(self.index['files'], ['x3']) - set(names))

    def test_x4_guards_once_in_steps_only(self):
        guards = core_set.on(self.guards, ['x4'])
        shared = min(guards)
        _, _, parts, _ = plan.select([], [], STEP, x4_guards=True, wanted=[shared],
                                     hits={'draw': {shared}}, seconds={shared: 1})
        self.assertEqual(set(parts['guard']), set(self.guards))
        self.assertFalse(parts['wanted'] or parts['cover'])
        names = [n for section in parts.values() for n in section]
        self.assertEqual(len(names), len(set(names)))
        self.assertEqual(core_set.on(names, ['x4']), guards)
        for args in [('--full', 'release'), ('--mapped',)]:
            self.assertIn('for steps only', self.planner('example', '--x4-guards', *args)[1])

    def test_prefer_held_then_cheapest_and_fill_to_three(self):
        groups = dict(a='files', b='files', c='web/', d='web/', e='web/', f='web/')
        costs = dict(a=9, b=1, c=5, d=3, e=2, f=2)
        hits = {'one': set('abcdef'), 'two': set('bcdef')}
        # a is held for one. Only b covers files for two. e wins a tie with f.
        self.assertEqual(plan.cover(hits, costs, groups, {'a'}), set('bef'))
        self.assertEqual(plan.cover({'one': set('cdef')}, costs, groups, set()), set('def'))
        self.assertEqual(plan.cover({'one': set('ab')}, costs, groups, set()), set('ab'))
        self.assertEqual(plan.cover({'one': set('abcdef')}, costs, groups, set('acd')), set())

    def test_cli_adds_other_group_and_prints_unreached(self):
        # This X4-only group and the progress bars have no place in the X3 base.
        case = min(self.index['sleep-png-x4'])
        bar = plan.guard_pair.BARS[0]
        with tempfile.TemporaryDirectory() as tmp:
            reach, costs, wanted, result = [Path(tmp) / n for n in ('reach', 'costs', 'wanted', 'result')]
            reach.write_text('status\tcase\tfunction\nnot reached\t\tmissing\n'
                             f'reached\t{case}\tdraw\nreached\tc2+{case}\tdraw\nreached\t{bar}+0\tsend\n')
            costs.write_text(f'case\tseconds\n{case}\t7\n{bar}\t4\n')
            wanted.write_text('x4-o0-d0-files\n')
            args = ['select_cases.py', 'HEAD', 'HEAD', str(STEP), '--reach', str(reach),
                    '--costs', str(costs), '--wanted', str(wanted)]
            out = io.StringIO()
            with patch.object(sys, 'argv', args), redirect_stdout(out):
                plan.main()
            text = out.getvalue()
            self.assertIn('# unreached: missing\n', text)
            self.assertIn('# Changed functions reached: 2 of 3\n', text)
            self.assertIn('[wanted] 1\nx4-o0-d0-files\n', text)
            self.assertIn('[cover] 2\n', text)
            self.assertIn(case, text.split('[cover]')[1].splitlines())
            self.assertIn(f'# runner: guard_pair.py for the next 1\n{bar}\n', text)
            result.write_text(text)
            self.assertTrue({bar, case} <= core_set.planned(result, self.index))

    def test_card_already_covers_group_and_bad_inputs_fail(self):
        case = min(self.index['sleep-png-x4'])
        args = dict(hits={'draw': {case}}, seconds={case: 2}, wanted=[case])
        _, _, parts, _ = plan.select(set(), [{}], STEP, **args)
        self.assertEqual(parts['wanted'], [case])
        self.assertFalse(parts['cover'])
        with self.assertRaisesRegex(ValueError, 'Missing costs'):
            plan.select(set(), [{}], STEP, hits=args['hits'], seconds={})
        with self.assertRaisesRegex(ValueError, 'Unknown wanted'):
            plan.select(set(), [{}], STEP, wanted=['bad'])

    def test_bad_reach_and_cost_tables_fail(self):
        with tempfile.TemporaryDirectory() as tmp:
            reach, costs = Path(tmp) / 'reach', Path(tmp) / 'costs'
            reach.write_text('status\tcase\tfunction\nreached\t\tmissing\n')
            costs.write_text('case\tseconds\n')
            with self.assertRaisesRegex(ValueError, 'Invalid reach row'):
                plan.recorded(reach, costs)
            for price in ('nan', 'inf', '-1', '1\nx3-o0-d0-files\t2'):
                costs.write_text(f'case\tseconds\nx3-o0-d0-files\t{price}\n')
                with self.assertRaisesRegex(ValueError, 'Invalid or repeated cost'):
                    plan.recorded(reach, costs)

    def test_forced_full_is_the_real_matrix(self):
        for machines in (plan.DEFAULT_MACHINES, plan.MACHINES):
            mode, why, parts, _ = plan.select({'f'}, [None], 3, full='RC', machines=machines)
            self.assertEqual((mode, why), ('full', 'RC'))
            self.assertEqual(set(parts['reachable']) | set(parts['guard']),
                             core_set.on(self.all.union(core_set.SD_LIST_GUARDS), machines))
            self.assertEqual(set(parts['paired']), core_set.on(plan.exercise.CASES, machines))

    def test_old_core_set_is_refused_but_full_still_works(self):
        step = json.loads(core_set.CORE.read_text())['step'] + core_set.MAX_AGE + 1
        with self.assertRaisesRegex(ValueError, 'core set refused: derived at step .*--full REASON'):
            select_both({'f'}, [{}, {}], step)
        step = json.loads(core_set.LANES.read_text())['step'] + core_set.MAX_AGE + 1
        with patch.object(core_set, 'load', return_value=[]), \
                self.assertRaisesRegex(ValueError, 'lane set refused: derived at step .*--full REASON'):
            select_both({'f'}, [{}, {}], step)
        self.assertEqual(select_both({'f'}, [{}, {}], step, full='RC')[0], 'full')

    def test_plan_names_the_runner_of_each_prefixed_case(self):
        out = io.StringIO()
        with patch.object(sys, 'argv', ['select_cases.py', 'HEAD', 'HEAD', str(STEP),
                                        '--machines', 'x3', 'x4']), redirect_stdout(out):
            plan.main()
        self.assertEqual(out.getvalue().splitlines()[-3:], [
            '# After a change of picture decoding, the pixel cache or a dictionary screen: '
            'picture_recovery.py --machines x3 x4',
            '# After a change of a page kept for a popup, screenshot feedback or sleep: '
            'presentation_faults.py --machines x3 x4',
            '# In every step also run on the candidate: plugin_toast.py --machines x3 x4 '
            '--cases sleep-xtc-gray sleep-xtc-gray-font sleep-xtc-gray-full',
        ])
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

    def test_mapped_groups_report_inventory_without_changing_sections(self):
        def output(groups):
            out = io.StringIO()
            with patch.object(sys, 'argv', ['select_cases.py', 'HEAD', 'HEAD', str(STEP)]), \
                    patch.object(plan, 'git', side_effect=lambda cmd, *_: 'f\0' if cmd == 'diff' else 'HEAD'), \
                    patch.object(plan, 'coverage', return_value={'f': groups}), redirect_stdout(out):
                plan.main()
            return out.getvalue().split('[guard]')

        notes, sections = output(['files', 'clock', 'sleep-png-x4'])
        self.assertEqual([line for line in notes.splitlines() if line.startswith('# mapped:')],
                         [f'# mapped: {g} {len(core_set.on(self.index[g], ["x3"]))}' for g in ('clock', 'files')])
        self.assertEqual(sections, output([])[1])

    def planner(self, path, *options, groups=(), step=STEP):
        out, err = io.StringIO(), io.StringIO()
        with patch.object(sys, 'argv', ['select_cases.py', 'HEAD', 'HEAD', str(step), *options]), \
                patch.object(plan, 'git', side_effect=lambda cmd, *_: path + '\0' if cmd == 'diff' else 'HEAD'), \
                patch.object(plan, 'coverage', return_value={path: groups}), redirect_stdout(out), redirect_stderr(err):
            try:
                plan.main()
            except SystemExit as exc:
                self.assertEqual(out.getvalue(), '')
                self.assertEqual(exc.code, 2)
        return out.getvalue(), err.getvalue()

    def test_mapped_only_without_records_or_current_sets(self):
        path = 'src/changed.cpp'
        groups = ['files', 'sleep-png-x4']
        for machines in (['x3'], ['x3', 'x4']):
            _, reason, _, notes = plan.select({path}, [{path: groups}], STEP, machines=machines)
            out, err = self.planner(path, '--mapped', '--machines', *machines, groups=groups, step=999)
            self.assertFalse(err)
            self.assertEqual(out.splitlines(), ['mapped ' + reason, '# Base machines: ' + ' '.join(machines),
                             *['# ' + n for n in notes if n.startswith(('mapped:', 'changed file,'))]])
        self.assertIn('source changes need --reach and --costs', self.planner(path, groups=groups)[1])
        for option in ('--reach', '--costs', '--wanted', '--full', '--sd-ui'):
            self.assertIn('--mapped cannot be combined', self.planner(path, '--mapped', option, 'file')[1])

    def test_only_firmware_sources_need_records(self):
        out, err = self.planner('test/xtc_parser/XtcParserTest.cpp')
        self.assertFalse(err)
        self.assertIn('core unknown reach:', out)
        for path in ('src/util/PluginEventIo.cpp', 'src/sync/SyncText.inc', 'rust/crates/xp-ffi/src/sdfont.rs',
                     'test/sdfont_legacy/load.rs', 'test/ui_screens/firmware/UiOracleEntry.cpp',
                     'test/ui_updates/UiUpdateOracle.cpp'):
            with self.subTest(path=path):
                self.assertIn('source changes need --reach and --costs', self.planner(path)[1])

    def test_group_without_an_x3_case_is_reported(self):
        maps = [{'f': ['sleep-png-x4', 'files']}, {}]
        _, _, _, notes = plan.select({'f'}, maps, STEP)
        self.assertIn('changed file, no case on x3: sleep-png-x4', notes)
        self.assertFalse(any('no case' in n for n in select_both({'f'}, maps, STEP)[3]))

    def test_cli_failures(self):
        for rev, step, *options in [('no-such-cut2-revision', '1'), ('no-such-cut2-revision', '1', '--mapped'),
                                    ('HEAD', '-1'), ('HEAD', 'oops')]:
            result = subprocess.run([sys.executable, '-B', plan.__file__, rev, 'HEAD', step, *options],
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
