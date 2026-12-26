"""Host tests for the staged network heap readings and the network label."""
import json
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import guard_pair
import network_heap as heap
import select_cases

RADIO_SCREENS = {'WifiSelection', 'NetworkModeSelection', 'CrossPointWebServer', 'CalibreConnect'}
OFFLINE = ('fixture-upd-', 'fixture-kosync-', 'fixture-koauth-', 'fixture-opds-', 'fixture-plugin-', 'fixture-hub-')


def reading(free=150000, minimum=100000, largest=115616, peak=120000):
    peaks = None if peak is None else [70000, *(peak if isinstance(peak, tuple) else [peak])]
    return heap.Reading([('home', 200000, 180000, 115616), ('list', free, minimum, largest)], peaks)


def trace(*events):
    """A trace.bin of (kind, pointer, size, old) events, each with one stack frame."""
    return b'HTRC\x02\0\0\0' + b''.join(struct.pack('<HHIIIQI', kind, 1, pointer, size, old, time, 0x42000000)
                                         for time, (kind, pointer, size, old) in enumerate(events))


class NetworkHeapTests(unittest.TestCase):
    def judge(self, parent, candidate, network=True, **options):
        sides = [[reading(**v) if isinstance(v, dict) else reading(v) for v in side] for side in (parent, candidate)]
        return heap.judge(*sides, network, **options)

    def action(self, *args, **options):
        result = self.judge(*args, **options)
        return result['action'], result.get('next')

    def row(self, result, metric, mark=None):
        found, = [r for r in result['rows'] if r['metric'] == metric and r['mark'] == (
            mark or ('boot 2' if metric == 'peak in use' else 'list'))]
        return found['class'], found['worse']

    def test_equal_first_pair_is_enough(self):
        for network in (True, False):
            result = self.judge([150000], [150000], network)
            self.assertEqual({row['class'] for row in result['rows']}, {'equal'})
            self.assertEqual(result['action'], 'accept')

    def test_better_is_never_a_stop(self):
        for metric, value in [('free', 190000), ('largest', 180000), ('min_free', 170000), ('peak in use', 80000)]:
            name = {'min_free': 'minimum', 'peak in use': 'peak'}.get(metric, metric)
            for network in (True, False):
                with self.subTest(metric=metric, network=network):
                    result = self.judge([{}], [{name: value}], network)
                    self.assertEqual((self.row(result, metric)[0], result['action']), ('better', 'accept'))

    def test_small_rise_is_reported_with_its_bytes_and_passes(self):
        for metric, value in [('free', 150000 - heap.RISE_LIMIT), ('largest', 115616 - heap.RISE_LIMIT),
                              ('peak in use', 120000 + heap.RISE_LIMIT)]:
            result = self.judge([{}], [{'peak in use': dict(peak=value)}.get(metric, {metric: value})], False)
            self.assertEqual((self.row(result, metric), result['action']),
                             (('small rise', heap.RISE_LIMIT), 'accept'))

    def test_rise_above_the_limit_stops(self):
        more = heap.RISE_LIMIT + 1
        for metric, value in [('free', dict(free=150000 - more)), ('largest', dict(largest=115616 - more)),
                              ('peak in use', dict(peak=120000 + more))]:
            with self.subTest(metric=metric):
                result = self.judge([{}], [value], False)
                self.assertEqual((self.row(result, metric), result['action']), (('rise', more), 'stop'))
                # A network case first takes more readings. It stops when they show the same.
                self.assertEqual(self.action([{}], [value]), ('more', [3, 3]))
                self.assertEqual(self.action([{}] * 3, [value] * 3), ('more', [6, 3]))
                self.assertEqual(self.action([{}] * 6, [value] * 3), ('stop', None))

    def test_minimum_is_placement_unless_the_peak_rose(self):
        for peak in (120000, 119000):
            result = self.judge([{}], [dict(minimum=91488, peak=peak)], False)
            self.assertEqual((self.row(result, 'min_free'), result['action']), (('placement', 8512), 'accept'))
        # The peak decides, not the size of the drop of the recorded minimum.
        result = self.judge([{}], [dict(minimum=91488, peak=120008)], False)
        self.assertEqual((self.row(result, 'min_free')[0], result['action']), ('small rise', 'accept'))
        result = self.judge([{}], [dict(minimum=99999, peak=121368)], False)
        self.assertEqual((self.row(result, 'peak in use'), result['action']), (('rise', 1368), 'stop'))

    def test_lower_minimum_without_a_trace_asks_for_one(self):
        old, low = dict(peak=None), dict(minimum=100000 - heap.RISE_LIMIT - 1, peak=None)
        for network in (True, False):
            result = self.judge([old], [low], network)
            self.assertEqual((result['action'], result['next'], result['trace']), ('more', [1, 1], True))
            self.assertEqual(self.row(result, 'min_free')[0], 'not traced')
            self.assertEqual(self.action([old], [dict(low, minimum=99999)], network), ('accept', None))
        self.assertEqual(self.action([old], [low], record=True), ('record', None))
        with self.assertRaisesRegex(ValueError, 'or none'):
            self.judge([old], [{}])

    def test_candidate_inside_the_range_of_the_parent_passes(self):
        # Table in a book asleep on X4, step 45: the peak depends on timing.
        parent = [dict(peak=v) for v in (160560, 161336, 160560)]
        result = self.judge(parent, [dict(peak=161328)] * 3)
        self.assertEqual((self.row(result, 'peak in use'), result['action']), (('inside the range', -8), 'accept'))
        self.assertEqual(self.action(parent[:1], [dict(peak=161328)]), ('more', [3, 3]))
        result = self.judge([150000, 148000, 150000], [148000, 149000, 148500])
        self.assertEqual((self.row(result, 'free'), result['action']), (('inside the range', 0), 'accept'))
        # One low reading outside the range still counts.
        self.assertEqual(self.action([150000] * 6, [150000, 149743, 150000]), ('stop', None))
        self.assertEqual(self.action([150000] * 6, [150000, 149744, 150000]), ('accept', None))

    def test_each_boot_counts_and_a_new_restart_is_not_hidden(self):
        result = self.judge([dict(peak=(120000, 90000))], [dict(peak=(120000, 91000))], False)
        self.assertEqual((self.row(result, 'peak in use', 'boot 3'), result['action']), (('rise', 1000), 'stop'))
        once, twice = dict(peak=120000), dict(peak=(120000, 90000))
        self.assertEqual(self.action([once], [twice], False), ('stop', None))
        self.assertEqual(self.action([once], [twice]), ('more', [3, 3]))
        result = self.judge([once, twice, once], [twice] * 3)
        self.assertEqual((self.row(result, 'boots', 'end')[0], result['action']), ('inside the range', 'accept'))

    def test_release_needs_traces_and_three_readings_even_when_equal(self):
        self.assertEqual(self.action([{}], [{}], release=True), ('more', [3, 3]))
        self.assertEqual(self.action([{}] * 3, [{}] * 3, release=True), ('accept', None))
        self.assertEqual(self.action([{}], [{}], False, release=True), ('accept', None))
        for count, network in [(3, True), (1, False)]:
            result = self.judge([dict(peak=None)] * count, [dict(peak=None)] * count, network, release=True)
            self.assertEqual((result['action'], result['next'], result['trace']), ('more', [count, count], True))

    def test_explained_shift_applies_to_free_and_minimum_only(self):
        parent = [reading()]
        candidate = [heap.Reading([('home', 197952, 177952, 115616), ('list', 147952, 97952, 115616)], [70000, 120000])]
        self.assertEqual(heap.judge(parent, candidate, True, shift=-2048)['action'], 'accept')
        self.assertEqual(heap.judge(parent, candidate, True)['action'], 'more')
        self.assertEqual(self.action([{}], [dict(free=147952, minimum=97952, largest=113568)], False, shift=-2048),
                         ('stop', None))

    def test_record_never_stops_a_network_case_and_changes_no_other(self):
        for readings in (1, 1), (3, 3), (6, 3):
            result = self.judge([150000] * readings[0], [100000] * readings[1], record=True)
            self.assertEqual((result['action'], self.row(result, 'free')), ('record', ('rise', 50000)))
        self.assertEqual(self.action([150000], [150000], record=True), ('accept', None))
        self.assertEqual(self.action([150000], [100000], False, record=True), ('stop', None))

    def test_bad_input_never_passes(self):
        with self.assertRaisesRegex(ValueError, '1\\+1'):
            self.judge([150000] * 2, [150000])
        with self.assertRaisesRegex(ValueError, 'different heap marks'):
            heap.judge([reading()], [heap.Reading(reading().marks[:1], [70000, 120000])], True)
        with self.assertRaisesRegex(ValueError, 'case ID'):
            heap.is_network('wifi')

    def test_peak_of_each_boot_from_a_trace(self):
        boot = (1, 0x100, 10, 0)  # 12 bytes and a header of 4
        data = trace(boot, (1, 0x200, 100, 0), (3, 0x300, 200, 0x200), (3, 0, 900, 0x300), (2, 0x300, 0, 0),
                     (2, 0, 0, 0), (1, 0, 5000, 0), boot, (1, 0x200, 40, 0), (3, 0, 0, 0x200))
        self.assertEqual(heap.boot_peaks(data), [16 + 204, 16 + 44])
        for bad, reason in [(b'', 'version'), (data[:8], 'empty'), (data[:-30], 'damaged|cut off'),
                            (data[:-1], 'damaged'), (trace((7, 1, 1, 0)), 'damaged')]:
            with self.assertRaisesRegex(ValueError, reason):
                heap.boot_peaks(bad)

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
        for name in ('sync/x3-o0-d0-offline', 'sync/x3-o0-d0-notes',
                     'web/x3-calibre-held1', 'opds/x4-o0-d1-book', 'plugin/x3-o0-d0-hub', 'clock/x3-o0-d0-picker',
                     'launch/x3-o0-d0-back-reader-sync', 'update/x3-o0-d0-ota-cancel', 'x4-o0-d0-wifi-t2'):
            self.assertIn(name, cases | {'x4-o0-d0-wifi-t2'})
            self.assertTrue(heap.is_network(name), name)
        for name in ('sync/x3-o0-d0-vocabulary', 'sync/x3-o0-d0-edit', 'sync/x3-o0-d0-recover',
                     'update/x3-o0-d0-fixture-upd-ota-1-theme0', 'update/x4-o0-d1-recovery',
                     'wake/x4-o0-d0-auto-xtc', 'timeout/x3-o0-d0-up', 'x3-o0-d0-general'):
            self.assertIn(name, cases)
            self.assertFalse(heap.is_network(name), name)

    def test_command_reads_captures_and_reports_the_next_step(self):
        with tempfile.TemporaryDirectory() as tmp:
            def capture(name, free, minimum=1, corrupt=0, peak=None):
                run = Path(tmp) / name / 'run'
                run.mkdir(parents=True)
                (run / 'run.jsonl').write_text(json.dumps(dict(step='shot', name='x')) + '\n' + json.dumps(dict(
                    step='heap', name='list', ok=True, free=free, min_free=minimum, largest=2,
                    heaps=[dict(corrupt=corrupt)])) + '\n')
                if peak:
                    (run / 'trace.bin').write_bytes(trace((1, 0x100, peak - 4, 0)))
                return Path(tmp) / name

            def command(case, parent, candidate, *options):
                result = subprocess.run([sys.executable, heap.__file__, case, '--parent', parent, '--candidate',
                                         candidate, *options], capture_output=True, text=True)
                return result.returncode, result.stdout + result.stderr
            old, same, high, low = (capture(n, v) for n, v in
                                    [('old', 9000), ('same', 9000), ('high', 9900), ('low', 8000)])
            bad = capture('bad', 9000, corrupt=1)
            wifi, offline = 'x3-o0-d0-wifi', 'x3-o0-d0-fixture-upd-ota-1-theme0'
            for case, candidate, status in [(wifi, same, 0), (wifi, high, 0), (offline, high, 0), (wifi, low, 3),
                                            (offline, low, 1), (wifi, bad, 2), (wifi, Path(tmp), 2)]:
                self.assertEqual(command(case, old, candidate)[0], status, (case, candidate))
            for case, candidate, status in [(wifi, low, 0), (wifi, bad, 2), (offline, low, 1)]:
                self.assertEqual(command(case, old, candidate, '--record')[0], status, (case, candidate))
            self.assertRegex(command(wifi, old, low, '--record')[1], r'list +free +9000 +8000 +\+1000 +rise')
            traced = capture('traced', 9000, 900, peak=5000)
            for name, peak, status, text in [('placed', 5000, 0, r'min_free +900 +300 +\+600 +placement'),
                                             ('small', 5100, 0, r'peak in use +5000 +5100 +\+100 +small rise'),
                                             ('rise', 5600, 1, r'peak in use +5000 +5600 +\+600 +rise')]:
                result = command(offline, traced, capture(name, 9000, 300, peak=peak))
                self.assertEqual(result[0], status, result[1])
                self.assertRegex(result[1], text)
            self.assertEqual(command(offline, traced, same)[0], 2)
            result = command(offline, capture('untraced', 9000, 900), capture('lower', 9000, 300))
            self.assertEqual(result[0], 3)
            self.assertIn('take 1+1 with --trace', result[1])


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
        taken, _, verdict = self.pairs('web/x3-calibre-held1', [5000, 4000, 5000], [4000, 5000, 5000])
        self.assertEqual((len(taken), verdict['action']), (6, 'accept'))
        taken, _, verdict = self.pairs('web/x3-calibre-held1', [5000] * 6, [4700] * 3)
        self.assertEqual((len(taken), len(set(taken)), verdict['action']), (9, 9, 'stop'))

    def test_record_takes_one_pair_and_keeps_a_wire_difference(self):
        taken, differences, verdict = self.pairs('web/x3-calibre-held1', [5000], [4000], record=True,
                                                 wire=lambda side, n: side)
        self.assertEqual((len(taken), verdict['action'], differences['candidate']), (2, 'record', ['wire']))

    def test_wire_difference_in_a_later_reading_is_kept(self):
        _, differences, verdict = self.pairs(
            'web/x3-calibre-held1', [5000, 4000, 5000], [4000, 5000, 5000],
            wire=lambda side, n: 'other' if (side, n) == ('candidate', 3) else 'same')
        self.assertEqual((differences['candidate'], verdict['action']), (['wire'], 'accept'))

    def test_web_actions_in_two_slots_use_different_ports(self):
        ports = []
        with patch.object(guard_pair.fault, 'run_with_breakpoint', side_effect=RuntimeError) as start:
            for port in (18080, 18081):
                with tempfile.NamedTemporaryFile() as out, self.assertRaises(RuntimeError):
                    guard_pair.run_web(['true'], None, Path(tempfile.gettempdir()), out, None, None, port)
                ports.append(start.call_args.kwargs['env']['X4NET'])
        self.assertTrue(all(',restrict=on,' in net for net in ports))
        self.assertIn('127.0.0.1:18080-:80', ports[0])
        self.assertIn('127.0.0.1:18081-:80', ports[1])

    def test_guard_forwards_by_lane(self):
        guards = json.loads((guard_pair.capture.HERE / 'guards.json').read_text())
        cases = [n for n in guards if n.startswith(('timeout/', 'wake/', 'web/'))]
        http = '-nic user,model=esp32_wifi,restrict=on,hostfwd=tcp:127.0.0.1:18080-:80'
        identity = dict(cli='cli', qemu='qemu', wire_plugin='wire')
        for case in [*cases, *guard_pair.BARS]:
            expected = None
            if case.startswith('web/'):
                expected = http
                if case in guard_pair.BARS:
                    expected += ',hostfwd=tcp:127.0.0.1:18180-:81'
            args = SimpleNamespace(case=case, gdb=None, port=18080)
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp, \
                    patch.object(guard_pair.fixtures, 'prepare', return_value=[]), \
                    patch.object(guard_pair.fault, 'run_with_breakpoint', side_effect=RuntimeError) as web, \
                    patch.object(subprocess, 'run', side_effect=RuntimeError) as direct:
                with self.assertRaises(RuntimeError):
                    guard_pair.run(args, Path(tmp), Path(tmp) / 'out', identity)
                self.assertEqual(web.call_count + direct.call_count, 1)
                call = web.call_args or direct.call_args
                self.assertEqual(call.kwargs.get('env', {}).get('X4NET'), expected)

    def test_bar_cases_open_calibre_and_forward_the_upload_port(self):
        suite = json.loads((guard_pair.capture.HERE / 'screens.json').read_text())
        plain = guard_pair.steps('web/x3-transfer-abort-chunk', suite)[2]
        for case in guard_pair.BARS:
            settings, _, steps = guard_pair.steps(case, suite)
            self.assertEqual(settings['screenInverted'], int('-d1-' in case))
            self.assertEqual(steps.count('press:down'), plain.count('press:down') + 1)
            self.assertTrue(heap.is_network(case))
        with patch.object(guard_pair.fault, 'run_with_breakpoint', side_effect=RuntimeError) as start, \
                tempfile.NamedTemporaryFile() as out, self.assertRaises(RuntimeError):
            guard_pair.run_web(['true'], None, Path(tempfile.gettempdir()), out, None, None, 18080, True)
        self.assertIn('127.0.0.1:18180-:81', start.call_args.kwargs['env']['X4NET'])

    def upload(self, answers):
        """held_upload() against a small WebSocket server. Returns the stops and the frames that arrived."""
        frames, stops = [], []
        server = socket.create_server(('127.0.0.1', 0))

        def serve():
            with server, server.accept()[0] as peer, peer.makefile('rb') as stream:
                while stream.readline().strip():
                    pass
                peer.sendall(b'HTTP/1.1 101 Switching Protocols\r\n\r\n')
                while head := stream.read(2):
                    size = head[1] & 127
                    size = int.from_bytes(stream.read(2), 'big') if size == 126 else size
                    self.assertEqual(stream.read(4), bytes(4))
                    frames.append((head[0], stream.read(size)))
                    if len(frames) == 1:
                        peer.sendall(answers)
        worker = threading.Thread(target=serve)
        worker.start()
        try:
            guard_pair.held_upload(server.getsockname()[1], lambda stop: stops.append(stop))
        finally:
            worker.join(10)
        return stops, frames

    def test_held_upload_skips_a_ping_and_stops_at_each_part(self):
        stops, frames = self.upload(b'\x89\x00\x81\x05READY')
        name, total = guard_pair.UPLOAD
        self.assertEqual(stops, ['bar0', 'bar40', 'bar80', 'done'])
        self.assertEqual(frames[0], (0x81, f'START:{name}:{total}:/'.encode()))
        self.assertEqual([len(data) * 100 // total for _, data in frames[1:]], [40, 40, 20])

    def test_held_upload_reports_a_refusal(self):
        with self.assertRaisesRegex(ValueError, 'Upload refused'):
            self.upload(b'\x81\x05ERROR')

    def test_offline_case_is_never_extended(self):
        taken, _, verdict = self.pairs('timeout/x3-o0-d0-up', [5000], [4700])
        self.assertEqual((len(taken), verdict['action']), (2, 'stop'))

    def test_missing_trace_ends_the_run_without_a_pass(self):
        def take(side, number):
            return {}, reading(minimum=100000 if side == 'parent' else 90000, peak=None)
        _, verdict = guard_pair.compare_pairs('timeout/x3-o0-d0-up', take)
        self.assertEqual(verdict['action'], 'more')


if __name__ == '__main__':
    unittest.main()
