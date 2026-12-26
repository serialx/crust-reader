"""Regression tests for the C3 theme matrix and its emulator evidence."""
import json
import unittest

from capture import HERE
from contracts import declared_cases
from themes import declared, initial, instrument, observe, run_key


class ThemeTests(unittest.TestCase):
    def setUp(self):
        self.suite = json.loads((HERE / 'screens.json').read_text())
        self.probe = {'stored': '0x10', 'metrics': '0x20', 'styles': {'0x40': 0, '0x44': 1}}

    def test_every_family_both_boards_and_polarities(self):
        sample = json.loads((HERE / 'coverage.json').read_text())['theme_coverage']['sample']
        self.assertEqual(set(sample), {'Home', 'Reader', 'Settings', 'Keys', 'Network', 'Errors', 'Sleep'})
        self.assertEqual({g for groups in sample.values() for g in groups}, set(self.suite['theme_matrix']))
        cases = declared_cases(self.suite)
        for family, groups in sample.items():
            for m in ['x3', 'x4']:
                for d in [0, 1]:
                    # A dropped repeat is covered by the case that stands for it (test_theme_repeats.py).
                    ran = {run_key(g) for g, machine, _, dark in cases.values() if machine == m and dark == d}
                    values = {g['theme'] for g in declared(self.suite)
                              if g['id'] in groups and 'theme' in g and run_key(g) in ran}
                    self.assertEqual(values, set(range(4 if family == 'Settings' else 5)), (family, m, d))

    def test_x3_drawing_matrix(self):
        coverage = json.loads((HERE / 'coverage.json').read_text())['theme_coverage']
        groups = {g for family in coverage['x3_themes'].values() for g in family}
        self.assertCountEqual(self.suite['x3_themes'], groups)
        cases = declared_cases(self.suite)
        for name in groups:
            spec = next(g for g in self.suite['groups'] if g['id'] == name)
            expected = {(o, d, t) for o in range(4 if spec.get('rotates') else 1)
                        for d in (0, 1) for t in range(4)}
            found = []
            for group, machine, orientation, dark in cases.values():
                if group['id'] != name:
                    continue
                if machine == 'x3':
                    found.append((orientation, dark, initial(group)))
                else:
                    self.assertNotIn('theme', group)
            self.assertCountEqual(found, expected, name)

    def test_card_font_must_load(self):
        from capture import check_ui_font
        found = [{'line': '[SDREG] Found family: NotoSans (3 sizes)'}]
        check_ui_font(found, 'NotoSans')
        with self.assertRaisesRegex(ValueError, 'unavailable'):
            check_ui_font(found, 'Other')
        with self.assertRaisesRegex(ValueError, 'unavailable'):
            check_ui_font(found + [{'line': "UI font 'NotoSans' missing or failed to load"}], 'NotoSans')

    def test_updates_have_three_cover_counterparts(self):
        groups = {g['id']: g for g in self.suite['groups']}
        for name, g in groups.items():
            if name.startswith('fixture-upd-') and name.endswith('-theme1'):
                counterpart = groups[name[:-1] + '2']
                self.assertEqual(counterpart, dict(g, id=name[:-1] + '2', machines=['x3'],
                                                  settings=dict(g['settings'], uiTheme=2)))
                self.assertEqual(initial(counterpart), 2)

    def test_every_group_can_be_selected(self):
        cases = declared_cases(self.suite, {'themes': list(range(5))})
        for g in self.suite['groups']:
            values = {case.get('theme') for case, *_ in cases.values() if case['id'] == g['id']}
            if g['id'] == 'sd-error':
                self.assertEqual(values, {None})
            else:
                self.assertEqual(values, set(range(4 if g['id'] == 'theme-picker' else 5)), g['id'])
        for g, machine, orientation, _ in cases.values():
            if 'theme' in g:
                self.assertEqual(g['settings']['uiTheme'], g['theme'])
            if g['id'] == 'clock':
                self.assertEqual(machine, 'x3')
            if not g.get('rotates'):
                self.assertEqual(orientation, 0)
        with self.assertRaisesRegex(ValueError, 'Invalid selection'):
            declared_cases(self.suite, {'themes': [5]})
        with self.assertRaisesRegex(ValueError, 'no declared cases'):
            declared_cases(self.suite, {'themes': [4], 'groups': ['theme-picker']})

    def test_each_shot_has_two_observations(self):
        self.assertEqual(list(instrument(['ready', 'shot:home', 'mark:end'], self.probe)),
                         ['ready', 'shot:home', 'hmp:xp /1bx 0x10', 'hmp:xp /1wx 0x20', 'mark:end'])

    def shot(self, name, t, raw, metrics, pixels='original'):
        return [{'step': 'shot', 'name': name, 't': t, 'pixels_sha256': pixels},
                {'step': 'hmp', 'output': f'10: {raw:#x}'},
                {'step': 'hmp', 'output': f'20: {metrics:#x}'}]

    def test_cold_load_and_grid_fallback_are_distinct(self):
        for group, raw in [({'id': 'home-theme-4', 'settings': {'uiTheme': 4}}, 1), ({'theme': 4}, 4)]:
            group['screens'] = [{'id': 'home'}]
            screens = [{'id': 'home'}]
            observe(self.shot('home', 1, raw, 0x44), self.probe, group, screens, [])
            self.assertEqual(screens[0]['theme'], {'stored': raw, 'installed': 1})
            for byte, pointer in [(raw, 0x40), (raw, 0x88), (5 - raw, 0x44)]:
                with self.assertRaisesRegex(ValueError, 'stored/style'):
                    observe(self.shot('home', 1, byte, pointer), self.probe, group, screens, [])

    def test_transfer_restart_drops_only_the_injected_theme(self):
        group = next(g for g in self.suite['groups'] if g['id'] == 'transfer')
        screens = [{'id': s['id']} for s in group['screens']]
        menu = self.shot('transfer-mode', 1, 4, 0x44)
        wifi = self.shot('transfer-wifi', 2, 1, 0x44)
        observe(menu + wifi, self.probe, dict(group, theme=4), screens, [])
        for rows in [self.shot('transfer-mode', 1, 1, 0x44) + wifi,
                     menu + self.shot('transfer-wifi', 2, 4, 0x44),
                     menu + self.shot('transfer-wifi', 2, 1, 0x40)]:
            with self.assertRaisesRegex(ValueError, 'stored/style'):
                observe(rows, self.probe, dict(group, theme=4), screens, [])
        rows = self.shot('transfer-mode', 1, 0, 0x40) + self.shot('transfer-wifi', 2, 0, 0x40)
        observe(rows, self.probe, dict(group, theme=0), screens, [])

    def test_wrong_probe_address(self):
        rows = self.shot('home', 1, 4, 0x44)
        rows[1]['output'] = '11: 0x04'
        with self.assertRaisesRegex(ValueError, 'invalid theme probe'):
            observe(rows, self.probe, {'theme': 4, 'screens': [{'id': 'home'}]}, [{'id': 'home'}], [])

    def test_picker_rejects_missed_press_install_and_replay_faults(self):
        group = {'theme': 0, 'screens': [
            {'id': 'confirm', 'steps': ['press:confirm'], 'next_theme': True, 'reloads': 1},
            {'id': 'replay', 'steps': ['press:back'], 'reloads': 0, 'replay_of': 'confirm'}]}
        screens = [{'id': s['id'], 'refresh_requests': ['fast']} for s in group['screens']]
        rows = self.shot('confirm', 2, 1, 0x44) + self.shot('replay', 4, 1, 0x44)
        install = {'t': 1, 'line': '[UI] Using Lyra theme'}
        refresh = {'t': 2, 'line': '[EPD] displayBuffer mode=2 off=0'}
        observe(rows, self.probe, group, screens, [install, refresh])
        self.assertEqual(screens[0]['theme_trace'], [install['line'], refresh['line']])
        for events in [[], [install, install], [install, dict(install, t=3)]]:
            with self.assertRaisesRegex(ValueError, 'installations'):
                observe(rows, self.probe, group, screens, events)
        with self.assertRaisesRegex(ValueError, 'replay pixels'):
            observe(rows[:3] + self.shot('replay', 4, 1, 0x44, 'changed'), self.probe, group, screens, [install])
        screens[1]['refresh_requests'].clear()
        with self.assertRaisesRegex(ValueError, 'one refresh'):
            observe(rows, self.probe, group, screens, [install])
