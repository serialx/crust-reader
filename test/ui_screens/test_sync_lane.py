"""The loopback script and comparison must fail closed on bad evidence."""
from copy import deepcopy
from http.client import HTTPConnection, IncompleteRead
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import sync_lane as lane
import session_clock


class SyncTest(unittest.TestCase):
    def test_script(self):
        calls = []
        with lane.serve(0, 'notes', calls) as port:
            client = HTTPConnection('127.0.0.1', port, timeout=2)
            for method, url, body in [('GET', '/syncs/progress/book', ''),
                                      ('PUT', '/syncs/progress', '{"percentage":0.9}'),
                                      ('POST', '/api/v1/stats/sessions', '{"items":[{"session_id":"x"}]}')]:
                client.request(method, url, body, {'X-Test': 'one'})
                reply = client.getresponse()
                data = reply.read()
                self.assertEqual(reply.status, 404 if method == 'GET' else 200)
                self.assertEqual(calls[-1]['method'], method)
                self.assertEqual(calls[-1]['path'], url)
                self.assertIn(('X-Test', 'one'), calls[-1]['headers'])
                self.assertEqual(calls[-1]['body'], body)
            self.assertEqual(data, b'{"accepted_session_ids": ["x"]}')

    def test_truncated(self):
        with lane.serve(0, 'truncated', []) as port:
            client = HTTPConnection('127.0.0.1', port, timeout=2)
            client.request('GET', '/syncs/progress/id')
            with self.assertRaises(IncompleteRead):
                client.getresponse().read()

    def test_unknown(self):
        with self.assertRaises(ValueError):
            lane.response('notes', 'GET', '/unexpected', b'')

    def test_differences(self):
        sample = dict(case='pull', shots={'choice': ['digest', 42]}, modes=['full', 'fast'],
                      files={'/progress.bin': 'digest'}, calls=[dict(method='GET', path='/syncs/progress/id',
                                                                  headers=[['X-Test', 'one']], body='')])
        lane.compare(sample, deepcopy(sample))
        for key in sample:
            fault = deepcopy(sample)
            del fault[key]
            with self.assertRaisesRegex(ValueError, key):
                lane.compare(sample, fault)
        for field in sample['calls'][0]:
            fault = deepcopy(sample)
            fault['calls'][0][field] = 'changed'
            with self.assertRaisesRegex(ValueError, 'calls'):
                lane.compare(sample, fault)

    def test_heap_for_join(self):
        for case in lane.CASES:
            script = lane.steps(case, heap=True)
            self.assertEqual([line for line in script if line.startswith('heap:')], ['heap:entry', 'heap:end'])
            self.assertEqual(script[:1] + script[2:-1], lane.steps(case))
        with patch.object(lane.network_heap, 'read') as read:
            read.return_value = lane.network_heap.Reading([('entry',), ('end',)], [1024])
            lane.check_heap('run')
            read.return_value = lane.network_heap.Reading([('entry',)], [1024])
            with self.assertRaisesRegex(ValueError, 'Missing heap'):
                lane.check_heap('run')

    def test_offline_never_makes_requests(self):
        sample = dict(case='offline', shots={'end': ['digest', 1]}, modes=['full'], files={}, calls=[])
        log = 'Entering activity: WifiSelection'
        lane.verify(sample, log)
        sample['calls'].append(dict(method='GET', path='/syncs/progress/book'))
        with self.assertRaisesRegex(ValueError, 'Unexpected offline requests'):
            lane.verify(sample, log)

    def test_reject_wrong_status_or_missing_trace(self):
        sample = dict(case='unauthorized', shots={'end': ['digest', 1]}, modes=['full'], files={},
                      calls=[dict(method='GET', path='/syncs/progress/book')])
        lane.verify(sample, 'Get progress response: 401')
        with self.assertRaisesRegex(ValueError, 'status 401'):
            lane.verify(sample, 'Get progress response: 200')
        sample['modes'].clear()
        with self.assertRaisesRegex(ValueError, 'panel refresh'):
            lane.verify(sample, 'Get progress response: 401')


class ContractTest(unittest.TestCase):
    def test_binary_session_tracks_its_own_renders(self):
        def compare(first, last, start, secs, title='Oracle', saved=None, rtc_error=0):
            rows = [dict(text='wait-log:Page render', guest_ms=guest, fw_ms=fw) for guest, fw in (first, last)]
            raw = json.dumps(dict(start=lane.RTC + start, secs=secs, title=title), separators=(',', ':')).encode()
            trace = 'uc8279_refresh frames\n'
            for (guest, _), now in zip((first, last), saved or [first[1], last[1]]):
                for value in [0, guest // 1000, 0, 9, 4, 1, 1, 26]:
                    trace += f'i2c_recv recv(addr:0x68) data:0x{value:02d}\n'
                epoch = lane.RTC + guest // 1000 + rtc_error
                trace += f' x11/a1   {now:08x}\n x12/a2   {epoch:08x} x13/a3   00000000\n'
            return lane.session_bytes(raw, trace, rows)

        first = (17580, 17019)
        last = (33246, 32695)
        ref = compare(first, last, 17, 15)
        self.assertEqual(ref, compare((18105, 17581), (34156, 33534), 18, 15))
        self.assertEqual(ref, compare((17729, 17169), (34154, 33595), 17, 16))
        # A 16,997 ms paint interval crossed the second during progress save.
        self.assertEqual(ref, compare((19915, 19407), (37053, 36404), 19, 17, saved=[19420, 36420]))
        self.assertNotEqual(ref, compare(first, last, 17, 15, 'Other'))
        for start, secs in [(18, 15), (17, 16), (17, 15.0)]:
            with self.subTest(start=start, secs=secs), self.assertRaises(ValueError):
                compare(first, last, start, secs)
        with self.assertRaises(ValueError):
            lane.session_bytes(b'{}', '', [{}, {}])
        with self.assertRaises(ValueError):
            compare(first, last, 17, 15, saved=[17018, 32700])
        with self.assertRaisesRegex(ValueError, 'RTC'):
            compare(first, last, 18, 15, rtc_error=1)

    def test_missing_or_ambiguous_session_symbol_stops_capture(self):
        symbol = '422ff4a8 t <xp_ui::reader::session::SessionAccounting>::render\n'
        with patch.object(session_clock, 'tool', return_value='nm'), \
                patch.object(session_clock.subprocess, 'check_output', side_effect=[symbol, '', symbol * 2]):
            self.assertIn('--qemu-arg=0x422ff4a8+1', lane.session_trace_args(self.out))
            for _ in range(2):
                with self.assertRaisesRegex(ValueError, 'Expected one'):
                    lane.session_trace_args(self.out)

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.out = Path(temp.name)
        (self.out / 'run').mkdir()
        (self.out / 'card').mkdir()
        (self.out / 'run/run.jsonl').write_text(json.dumps(dict(step='mark', name='end', guest_ms=60000)))
        self.ident = 'abcdef01' * 4
        self.stamp = lane.RTC + 15

    def notes(self, *, card_id=None, device=None, extra=0, card_stamp=None):
        stamp = self.stamp if card_stamp is None else card_stamp
        raw = bytearray(210)
        raw[:3] = b'\x04\x01\x00'
        raw[67:71] = stamp.to_bytes(4, 'little')
        raw[92:124] = (card_id or self.ident).encode()
        raw[125] = extra
        session = b'{"start":1735700000,"secs":60}'
        files = {}
        for path, data in [('clippings/epub_3902228356.bin', raw), ('reading_sessions.jsonl', session)]:
            dest = self.out / 'card' / str(len(files))
            dest.write_bytes(data)
            files['/.crosspoint/' + path] = lane.capture.sha(dest)

        def upload(path, **batch):
            return dict(path='/api/v1/' + path, body=json.dumps(batch, separators=(',', ':')))

        calls = [dict(path='/api/v1/clippings/book'),
                 upload('clippings/book', items=[dict(id=self.ident, created_at=self.stamp)]),
                 upload('stats/sessions', device_time=device if device is not None else self.stamp + 1,
                        items=[dict(started_at=1735700000, ended_at=1735700060, seconds=60)])]
        lane.capture.save(self.out / 'result.json', dict(case='notes', files=files, calls=calls))
        return lane.compared(self.out)

    def test_only_generated_values_change(self):
        first = self.notes()
        self.ident = '01234567' * 4
        self.stamp += 2
        lane.compare(first, self.notes())
        self.assertIn(self.ident, (self.out / 'result.json').read_text())
        self.assertNotIn(self.ident, (self.out / 'compared.json').read_text())
        with self.assertRaisesRegex(ValueError, 'files'):
            lane.compare(first, self.notes(extra=1))

    def test_bad_id_shape(self):
        self.ident = 'Z' * 32
        with self.assertRaisesRegex(ValueError, 'Invalid clipping ID'):
            self.notes()

    def test_card_upload_disagreement(self):
        for fault in [dict(card_id='0' * 32), dict(card_stamp=self.stamp + 1)]:
            with self.assertRaisesRegex(ValueError, 'card and upload disagree'):
                self.notes(**fault)

    def test_time_window_and_order(self):
        for device in (lane.RTC + 61, self.stamp - 1, str(self.stamp), float(self.stamp)):
            with self.assertRaisesRegex(ValueError, 'Timestamp'):
                self.notes(device=device)
        self.stamp = lane.RTC - 1
        with self.assertRaisesRegex(ValueError, 'Timestamp'):
            self.notes()

    def test_automatic_device_ahead_counts(self):
        def record(refreshes, paints):
            (self.out / 'run/log.txt').write_text('[FBF] KOReaderSync bands=14\n' * paints)
            sample = dict(case='device-ahead', shots={'end': ['pixels', refreshes]},
                          modes=['fast'] * refreshes, files={'progress': 'digest'}, calls=[{'body': 'put'}])
            lane.capture.save(self.out / 'result.json', sample)
            return lane.compared(self.out)

        reference = record(31, 4)
        lane.compare(reference, record(32, 5))
        self.assertEqual(len(json.loads((self.out / 'result.json').read_text())['modes']), 32)
        for field in ('pixels', 'files', 'calls'):
            with self.assertRaisesRegex(ValueError, field):
                lane.compare(reference, dict(record(32, 5), **{field: 'changed'}))
        for counts in [(30, 4), (33, 5), (31, 3), (32, 6)]:
            with self.assertRaisesRegex(ValueError, 'Unexpected device-ahead counts'):
                record(*counts)

    def test_history_keeps_prior_bytes(self):
        def history(prior):
            dest = self.out / 'card/0'
            dest.write_text(prior + '\n' + '{"id":"%s","timestamp":%d}\n' % (self.ident, self.stamp))
            files = {'/vocabulary.jsonl': lane.capture.sha(dest)}
            lane.capture.save(self.out / 'result.json', dict(case='recover', calls=[], files=files))
            return lane.compared(self.out)

        first = history('{"word":"prior"}')
        self.ident = '0' * 32
        self.stamp += 5
        lane.compare(first, history('{"word":"prior"}'))
        with self.assertRaisesRegex(ValueError, 'files'):
            lane.compare(first, history('{"word":"Prior"}'))
        self.ident = 'a' * 31
        with self.assertRaisesRegex(ValueError, 'Invalid vocabulary ID'):
            history('{"word":"prior"}')

    def test_sleep_session_timing(self):
        def sleep(start, secs=15, mac='525400123456', zone=0, missing=False, **change):
            def encode(value):
                return json.dumps(value, separators=(',', ':'))

            path = '/.crosspoint/reading_sessions.jsonl'
            card = self.out / 'card/0'
            card.write_text(encode(dict(start=start, secs=secs, tz=zone)) + '\n')
            item = dict(started_at=start, ended_at=start + secs, seconds=secs, session_id=f'{start}-{mac}')
            item.update(change)
            call = dict(path='/api/v1/stats/sessions', body=encode(dict(device_time=start + secs, items=[item])))
            files = {} if missing else {path: lane.capture.sha(card)}
            lane.capture.save(self.out / 'result.json', dict(case='sleep', files=files, calls=[call]))
            return lane.compared(self.out)

        ref = sleep(self.stamp)
        lane.compare(ref, sleep(self.stamp + 1))
        other = sleep(self.stamp, secs=16)
        (self.out / 'compared.json').unlink()
        self.assertEqual(lane.compared(self.out, save=False), other)
        self.assertFalse((self.out / 'compared.json').exists())
        original = deepcopy(other)
        lane.compare(ref, other)
        lane.compare(other, ref)
        self.assertEqual(other, original)
        for before, after in [(14, 15), (16, 17), (17, 17)]:
            with self.subTest(before=before, after=after), self.assertRaisesRegex(
                    ValueError, f'parent {before} s, candidate {after} s'):
                lane.compare(sleep(self.stamp, secs=before), sleep(self.stamp, secs=after))
        for fault in [dict(mac='525400123457'), dict(zone=1), dict(utc_offset_minutes=1)]:
            with self.subTest(fault=fault), self.assertRaisesRegex(ValueError, 'Sync evidence differs'):
                lane.compare(ref, sleep(self.stamp, **fault))
        for fault in [dict(started_at=self.stamp - 1), dict(ended_at=self.stamp + 16), dict(seconds=16),
                      dict(session_id=f'{self.stamp + 1}-525400123456'), dict(missing=True)]:
            with self.subTest(fault=fault), self.assertRaises(ValueError):
                sleep(self.stamp, **fault)
