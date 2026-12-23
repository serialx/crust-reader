"""Host tests for the staged network heap readings and the network label."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import guard_pair
import network_heap as heap
import select_cases

RADIO_SCREENS = {'WifiSelection', 'NetworkModeSelection', 'CrossPointWebServer', 'CalibreConnect'}
OFFLINE = ('fixture-upd-', 'fixture-kosync-', 'fixture-koauth-', 'fixture-opds-', 'fixture-plugin-', 'fixture-hub-')


def reading(free, minimum=100000, largest=115616):
    return [('home', 200000, 180000, 115616), ('list', free, minimum, largest)]


class NetworkHeapTests(unittest.TestCase):
    def action(self, parent, candidate, network=True, **options):
        return heap.judge([reading(*v) if isinstance(v, tuple) else reading(v) for v in parent],
                          [reading(*v) if isinstance(v, tuple) else reading(v) for v in candidate],
                          network, **options)

    def test_equal_first_pair_is_enough(self):
        self.assertEqual(self.action([150000], [150000])['action'], 'accept')

    def test_first_pair_outside_a_limit_asks_for_three(self):
        # Lower, higher, minimum only and largest block only.
        for value in (149999, 150001, 149000, (150000, 99000), (150000, 100000, 110592)):
            with self.subTest(value=value):
                result = self.action([150000], [value])
                self.assertEqual((result['action'], result['next']), ('more', [3, 3]))

    def test_overlap_of_three_is_accepted_and_disjoint_ranges_ask_for_six(self):
        self.assertEqual(self.action([150000, 150020, 149990], [149996, 149980, 150000])['action'], 'accept')
        result = self.action([150000] * 3, [149900] * 3)
        self.assertEqual((result['action'], result['next']), ('more', [6, 3]))

    def test_defects_still_stop_after_the_last_step(self):
        for value, reason in [(149900, 'disjoint'), (150100, 'disjoint'), (149000, 'lower by more'),
                              ((150000, 100000, 110592), 'largest')]:
            with self.subTest(value=value):
                result = self.action([150000] * 6, [value] * 3)
                self.assertEqual(result['action'], 'stop')
                self.assertTrue(any(reason in text for row in result['failures'] for text in row['reasons']))
        # One low reading inside overlapping ranges is still a loss to report.
        self.assertEqual(self.action([150000] * 6, [150000, 149743, 150000])['action'], 'stop')
        self.assertEqual(self.action([150000] * 6, [150000, 149744, 150000])['action'], 'accept')

    def test_release_needs_three_readings_even_when_equal(self):
        result = self.action([150000], [150000], release=True)
        self.assertEqual((result['action'], result['next']), ('more', [3, 3]))
        self.assertEqual(self.action([150000] * 3, [150000] * 3, release=True)['action'], 'accept')

    def test_other_groups_stop_on_any_difference_in_the_first_pair(self):
        self.assertEqual(self.action([150000], [150000], network=False)['action'], 'accept')
        for value in (149996, 150004):
            self.assertEqual(self.action([150000], [value], network=False)['action'], 'stop')
        self.assertEqual(self.action([150000], [150000], network=False, release=True)['action'], 'accept')

    def test_explained_shift_applies_to_free_and_minimum_only(self):
        moved = (147952, 97952, 115616)
        parent, candidate = [reading(150000)], [[('home', 197952, 177952, 115616), reading(*moved)[1]]]
        self.assertEqual(heap.judge(parent, candidate, True, shift=-2048)['action'], 'accept')
        self.assertEqual(heap.judge(parent, candidate, True)['action'], 'more')

    def test_record_never_stops_a_network_case_and_changes_no_other(self):
        for readings in (1, 1), (3, 3), (6, 3):
            result = self.action([150000] * readings[0], [100000] * readings[1], record=True)
            self.assertEqual(result['action'], 'record')
            self.assertTrue(result['failures'])
        self.assertEqual(self.action([150000], [150000], record=True)['action'], 'accept')
        # The batch tier still extends and then stops on the same loss.
        self.assertEqual(self.action([150000], [100000])['action'], 'more')
        self.assertEqual(self.action([150000] * 6, [100000] * 3)['action'], 'stop')
        self.assertEqual(self.action([150000], [149996], network=False, record=True)['action'], 'stop')

    def test_bad_input_never_passes(self):
        with self.assertRaisesRegex(ValueError, '1\\+1'):
            self.action([150000] * 2, [150000])
        with self.assertRaisesRegex(ValueError, 'different heap marks'):
            heap.judge([reading(1)], [reading(1)[:1]], True)
        with self.assertRaisesRegex(ValueError, 'case ID'):
            heap.is_network('wifi')

    def test_every_radio_screen_is_labelled_and_offline_fixtures_are_not(self):
        suite = json.loads((Path(heap.__file__).parent / 'screens.json').read_text())
        offline = []
        for group in suite['groups']:
            labelled = heap.is_network('x3-o0-d0-' + group['id'])
            screens = {screen['activity'] for screen in group['screens']}
            if screens & RADIO_SCREENS:
                self.assertTrue(labelled, group['id'])
            if group['id'].startswith(OFFLINE):
                offline.append(group['id'])
                self.assertFalse(labelled, group['id'])
                self.assertTrue(group['fixture'].startswith('entry-'), group['id'])
                self.assertFalse(screens & RADIO_SCREENS, group['id'])
        self.assertEqual(len([g for g in offline if g.startswith('fixture-upd-')]),
                         len([g for g in suite['groups'] if g['id'].startswith('fixture-upd-')]))
        for prefix in OFFLINE:
            self.assertTrue(any(g.startswith(prefix) for g in offline), prefix)

    def test_labels_cover_the_supplements(self):
        cases = set().union(*select_cases.inventory().values())
        for name in cases:
            heap.is_network(name)
        for name in ('web/x3-calibre-held1', 'opds/x4-o0-d1-book', 'plugin/x3-o0-d0-hub', 'clock/x3-o0-d0-picker',
                     'launch/x3-o0-d0-back-reader-sync', 'update/x3-o0-d0-ota-cancel', 'x4-o0-d0-wifi-t2'):
            self.assertIn(name, cases | {'x4-o0-d0-wifi-t2'})
            self.assertTrue(heap.is_network(name), name)
        for name in ('update/x3-o0-d0-fixture-upd-ota-1-theme0', 'update/x4-o0-d1-recovery',
                     'wake/x4-o0-d0-auto-xtc', 'timeout/x3-o0-d0-up', 'x3-o0-d0-general'):
            self.assertIn(name, cases)
            self.assertFalse(heap.is_network(name), name)

    def test_command_reads_captures_and_reports_the_next_step(self):
        with tempfile.TemporaryDirectory() as tmp:
            def capture(name, free, corrupt=0):
                run = Path(tmp) / name / 'run'
                run.mkdir(parents=True)
                (run / 'run.jsonl').write_text(json.dumps(dict(step='shot', name='x')) + '\n' + json.dumps(dict(
                    step='heap', name='list', ok=True, free=free, min_free=1, largest=2,
                    heaps=[dict(corrupt=corrupt)])) + '\n')
                return Path(tmp) / name
            old, same, low = capture('old', 9000), capture('same', 9000), capture('low', 8000)
            bad = capture('bad', 9000, corrupt=1)
            for case, candidate, status in [('x3-o0-d0-wifi', same, 0), ('x3-o0-d0-wifi', low, 3),
                                            ('x3-o0-d0-fixture-upd-ota-1-theme0', low, 1),
                                            ('x3-o0-d0-wifi', bad, 2), ('x3-o0-d0-wifi', Path(tmp), 2)]:
                result = subprocess.run([sys.executable, heap.__file__, case, '--parent', old,
                                         '--candidate', candidate], capture_output=True, text=True)
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
            for case, candidate, status in [('x3-o0-d0-wifi', low, 0), ('x3-o0-d0-wifi', bad, 2),
                                            ('x3-o0-d0-fixture-upd-ota-1-theme0', low, 1)]:
                result = subprocess.run([sys.executable, heap.__file__, case, '--parent', old, '--candidate',
                                         candidate, '--record'], capture_output=True, text=True)
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                if not status:
                    self.assertIn('list free: parent [9000], candidate [8000]', result.stdout)


class PairTests(unittest.TestCase):
    def pairs(self, case, parent, candidate, wire=lambda side, n: 'same', **options):
        taken = []

        def take(side, number):
            taken.append((side, number))
            values = parent if side == 'parent' else candidate
            return dict(wire=wire(side, number)), reading(values[number - 1])
        return taken, *guard_pair.compare_pairs(case, take, **options)

    def test_stable_web_case_takes_one_pair_and_release_three(self):
        taken, differences, verdict = self.pairs('web/x3-calibre-held1', [5000], [5000])
        self.assertEqual(taken, [('parent', 1), ('candidate', 1)])
        self.assertEqual((differences['candidate'], verdict['action']), ([], 'accept'))
        taken, _, verdict = self.pairs('web/x3-calibre-held1', [5000] * 3, [5000] * 3, release=True)
        self.assertEqual((len(taken), verdict['action']), (6, 'accept'))

    def test_noise_extends_to_three_and_a_real_loss_stops_at_six_and_three(self):
        taken, _, verdict = self.pairs('web/x3-calibre-held1', [5000, 4990, 5000], [4990, 5000, 5000])
        self.assertEqual((len(taken), verdict['action']), (6, 'accept'))
        taken, _, verdict = self.pairs('web/x3-calibre-held1', [5000] * 6, [4900] * 3)
        self.assertEqual((len(taken), len(set(taken)), verdict['action']), (9, 9, 'stop'))

    def test_record_takes_one_pair_and_keeps_a_wire_difference(self):
        taken, differences, verdict = self.pairs('web/x3-calibre-held1', [5000], [4000], record=True,
                                                 wire=lambda side, n: side)
        self.assertEqual((len(taken), verdict['action'], differences['candidate']), (2, 'record', ['wire']))

    def test_wire_difference_in_a_later_reading_is_kept(self):
        _, differences, verdict = self.pairs(
            'web/x3-calibre-held1', [5000, 4990, 5000], [4990, 5000, 5000],
            wire=lambda side, n: 'other' if (side, n) == ('candidate', 3) else 'same')
        self.assertEqual((differences['candidate'], verdict['action']), (['wire'], 'accept'))

    def test_web_actions_in_two_slots_use_different_ports(self):
        ports = []
        with patch.object(guard_pair.fault, 'run_with_breakpoint', side_effect=RuntimeError) as start:
            for port in (18080, 18081):
                with tempfile.NamedTemporaryFile() as out, self.assertRaises(RuntimeError):
                    guard_pair.run_web(['true'], None, Path(tempfile.gettempdir()), out, None, None, port)
                ports.append(start.call_args.kwargs['env']['X4NET'])
        self.assertIn('127.0.0.1:18080-:80', ports[0])
        self.assertIn('127.0.0.1:18081-:80', ports[1])

    def test_offline_case_is_never_extended(self):
        taken, _, verdict = self.pairs('timeout/x3-o0-d0-up', [5000], [4996])
        self.assertEqual((len(taken), verdict['action']), (2, 'stop'))


if __name__ == '__main__':
    unittest.main()
