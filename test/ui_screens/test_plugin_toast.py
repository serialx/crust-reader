"""Host checks for the plugin toast cases and their order check."""
import copy
import json
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock

import fault
import plugin_toast as toast

ALPHA, BETA, DOWNLOAD = '/alpha/{event.n}', '/beta/{event.n}', 'displayBuffer mode=2'


def result(variant='all', case='sleep-home', activity='Home'):
    """Three pictures, then one refresh per delivered request."""
    painted = 0 if variant == 'refused' else 1
    calls, count, events = [], 3, [[1, 'activity', 'Entering activity: Boot'], [2, 'activity', 'Exiting activity: Boot'],
                                   [2, 'activity', 'Entering activity: ' + activity]]
    events += [[None, 'refresh', DOWNLOAD]] * 3
    for path in toast.expected_calls('sleep', variant, 0):
        if path.startswith('/beta') and not any('alpha: drained' in e[2] for e in events):
            events.append([9, 'plugin', 'alpha: drained (stalled=0)'])
        calls.append([path, count])
        shown = 0 if variant == 'failed' and path == '/alpha/2' else painted
        events += [[None, 'refresh', DOWNLOAD]] * shown
        count += shown
    events.append([10, 'plugin', 'beta: drained (stalled=0)'])
    return dict(case=case, variant=variant, machine='x3', calls=calls, events=events)


class ToastTests(unittest.TestCase):
    def check(self, value, activity='Home'):
        toast.check(value, activity, 'sleep', 0)

    def test_one_toast_per_delivered_line(self):
        for variant in ('all', 'failed', 'refused'):
            with self.subTest(variant=variant):
                self.check(result(variant))

    def test_a_late_or_missing_toast_fails(self):
        late = result()
        late['calls'][1][1] -= 1  # The second request left before the first toast.
        missing = result()
        missing['events'].pop(-2)
        double = result('refused')
        double['events'].insert(-1, [None, 'refresh', DOWNLOAD])
        for value in (late, missing, double):
            with self.assertRaisesRegex(RuntimeError, 'refreshes after'):
                self.check(value)

    def test_wrong_request_or_screen_fails(self):
        value = result()
        lost = copy.deepcopy(value)
        lost['calls'].pop()
        with self.assertRaisesRegex(RuntimeError, 'requests'):
            self.check(lost)
        with self.assertRaisesRegex(RuntimeError, 'ran over'):
            self.check(value, 'Details')

    def test_the_second_drain_after_a_join(self):
        joined = ['/alpha/1', '/alpha/2', '/beta/1']
        for trigger, again, variant, calls in (
                ('join', True, 'failed', [*joined, '/alpha/2']),
                ('join', False, 'failed', joined),
                ('join', True, 'refused', joined),
                ('join-sleep', True, 'failed', [*joined, '/alpha/2', '/alpha/2', BETA]),
                ('join-sleep', True, 'refused', [*joined, ALPHA, BETA]),
                ('join-sleep', True, 'all', [*joined, ALPHA, BETA])):
            with self.subTest(trigger=trigger, again=again, variant=variant):
                self.assertEqual(toast.expected_calls(trigger, variant, 0, again), calls)

    def transfer(self, *shown):
        """Transfer with a rejected line: shown refreshes after each of the four requests."""
        events = [[1, 'activity', 'Entering activity: CrossPointWebServer'], [1, 'activity', 'Entering activity: WifiSelection']]
        calls, count = [], 0
        for i, (path, refreshes) in enumerate(zip(['/alpha/1', '/alpha/2', '/beta/1', '/alpha/2'], shown, strict=True)):
            calls.append([path, count])
            events += [[None, 'refresh', DOWNLOAD]] * refreshes
            count += refreshes
            if i in (1, 3):
                events.append([2, 'plugin', 'alpha: drained (stalled=1)'])
            if i == 2:
                events.append([2, 'plugin', 'beta: drained (stalled=0)'])
                events.append([2, 'activity', 'Exiting activity: WifiSelection'])
        return dict(case='join-transfer', variant='failed', machine='x3', calls=calls, events=events)

    def test_a_rejected_line_is_sent_again_without_a_toast(self):
        for after_the_picker in (1, 2):  # A toast, and possibly the page under the picker.
            toast.check(self.transfer(1, 0, after_the_picker, 0), 'WifiSelection', 'join', 0)
        for shown in ((1, 1, 1, 0), (1, 0, 1, 1), (0, 0, 1, 0)):
            with self.subTest(shown=shown), self.assertRaisesRegex(RuntimeError, 'refreshes after'):
                toast.check(self.transfer(*shown), 'WifiSelection', 'join', 0)

    def test_queues_and_silent_address(self):
        with tempfile.TemporaryDirectory() as tmp:
            for silent in (False, True):
                made = toast.plugins(Path(tmp) / str(silent), 18080, silent)
                for (folder, _), host, lines in zip(made, ('10.0.2.9' if silent else '10.0.2.2', '10.0.2.2'), (2, 1)):
                    device = json.loads((folder / 'device.json').read_text())
                    self.assertEqual(device['events']['sleep.enter']['request']['url'],
                                     f'http://{host}:18080/{folder.name}/{{event.n}}')
                    self.assertEqual(len((folder / 'events.jsonl').read_text().splitlines()), lines)

    def test_every_case_names_a_real_group(self):
        suite = json.loads((toast.HERE / 'screens.json').read_text())
        for name, (group_id, count, _, trigger) in toast.CASES.items():
            with self.subTest(case=name):
                group = toast.find_group(suite, group_id)
                self.assertLessEqual(count, len(group['screens']))
                for machine in ('x3', 'x4'):
                    lines = toast.steps(group, count, trigger, 'all', machine)
                    self.assertIn('wait-log:\\[PEVT\\] beta: drained', lines)
                    self.assertEqual(any(line.startswith('press:power') for line in lines), trigger.endswith('sleep'))

    def test_a_local_group_changes_only_its_fixture_and_settings(self):
        suite = json.loads((toast.HERE / 'screens.json').read_text())
        before = copy.deepcopy(suite)
        base, full, font = (toast.find_group(suite, n) for n in ('xtc-gray', 'xtc-gray-full', 'xtc-gray-font'))
        self.assertEqual((full['fixture'], full['settings']), ('xtc-gray-full', base['settings']))
        self.assertEqual(font['settings'], dict(base['settings'], uiFontFamilyName='NotoSans'))
        self.assertEqual(full['screens'], base['screens'])
        self.assertEqual(suite, before)

    def test_gray_fixtures(self):
        with tempfile.TemporaryDirectory() as tmp:
            for kind, size in (('xtc-gray', (480, 800)), ('xtc-gray-full', (528, 792)),
                               ('xtc-gray+sd-ui-font', (480, 800))):
                case = Path(tmp) / kind
                case.mkdir()
                assets = {target + path.name: path for path, target in toast.fixtures.prepare(case, kind)}
                page = assets['/Oracle.xtc'].read_bytes()
                at = page.index(b'XTH\0')
                self.assertEqual(struct.unpack_from('<HH', page, at + 4), size)
            self.assertEqual({p.name for p in assets['/.fontsNotoSans'].iterdir()},
                             {f'NotoSans_{n}.cpfont' for n in (8, 10, 12)})

    def test_golden_names_real_cases_and_rejects_a_change(self):
        golden = json.loads(toast.GOLDEN.read_text())
        self.assertEqual(set(golden), {f'{c}-all-{m}-{d}' for c in toast.CASES if 'xtc' in c
                                       for m in ('x3', 'x4') for d in (0, 1)})
        value = dict(result(), triggers=20, transactions=300, wire_sha256='a', shots=[('page', 'p'), ('end', 'e')])
        kept = {'case': toast.summary(value)}
        toast.check_golden(value, 'case', kept)
        toast.check_golden(value, 'no entry', kept)
        for change in (dict(wire_sha256='b'), dict(shots=[('page', 'p'), ('end', 'f')]), dict(events=value['events'][:-2])):
            with self.assertRaisesRegex(RuntimeError, 'differs from plugin_toast.golden.json'):
                toast.check_golden(dict(value, **change), 'case', kept)


class DeniedTests(unittest.TestCase):
    def test_denied_functions_are_patched_before_the_guest_runs_on(self):
        for name in (None, 'panic-reset', 'wifi-scan'):
            with self.subTest(fault=name), tempfile.TemporaryDirectory() as tmp:
                case, script = Path(tmp), None
                popen = Mock(side_effect=RuntimeError('stop'))
                original, fault.subprocess.Popen = fault.subprocess.Popen, popen
                try:
                    with self.assertRaisesRegex(RuntimeError, 'stop'):
                        fault.run_with_breakpoint([], case, case, Mock(), Mock(), 'gdb', name, denied=['first', 'second'])
                finally:
                    fault.subprocess.Popen = original
                script, = case.glob('*.gdb')
                text = script.read_text()
                order = [text.index('&first'), text.index('&second'), text.rindex('detach')]
                self.assertEqual(order, sorted(order))
                self.assertEqual(text.count('0x8082\n'), 2 + 2)

    def test_denial_after_a_restart_waits_for_the_console(self):
        with tempfile.TemporaryDirectory() as tmp:
            case, cmd = Path(tmp), []
            original, fault.subprocess.Popen = fault.subprocess.Popen, Mock(side_effect=RuntimeError('stop'))
            try:
                with self.assertRaisesRegex(RuntimeError, 'stop'):
                    fault.run_with_breakpoint(cmd, case, case, Mock(), Mock(), 'gdb', None, denied=['popup'],
                                              after=(case / 'console', 'Entering', 1))
            finally:
                fault.subprocess.Popen = original
            text = (case / 'denied.gdb').read_text()
            self.assertNotIn('--qemu-arg=-S', cmd)  # The guest runs on until the restart.
            self.assertNotIn('hbreak', text)
            order = [text.index("count('Entering')"), text.index('target remote'), text.index('&popup'), text.rindex('detach')]
            self.assertEqual(order, sorted(order))


if __name__ == '__main__':
    unittest.main()
