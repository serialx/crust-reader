"""Host checks for synthetic cards, loopback replies and the paired comparison."""
import copy
import http.client
import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch

import plugin_service as service


class ServiceTests(unittest.TestCase):
    def test_forwards_by_service(self):
        nic = '-nic user,model=esp32_wifi'
        restricted = nic + ',restrict=on'
        http = restricted + ',guestfwd=tcp:10.0.2.2:19310-guest-http'
        expected = dict.fromkeys(('budget', 'catalog', 'password', 'login'), nic)
        expected['reader'] = restricted + ',guestfwd=tcp:10.0.2.2:19310-cmd:RELAY'
        expected.update(dict.fromkeys(('offline', 'download', 'replace', 'cut', 'error', 'timeout', 'lists'), http))
        expected['jobs'] = (restricted + ',hostfwd=tcp:127.0.0.1:19310-:80,'
                            'guestfwd=tcp:10.0.2.2:19410-cmd:RELAY')
        self.assertEqual(set(expected), set(service.CASES))
        identity = dict(cli='cli', qemu='qemu', wire_plugin='wire')
        for name, network in expected.items():
            seen = []

            def capture_network(*args, env, **kwargs):
                self.assertEqual('--trace-session' in args[0], name in ('reader', 'offline'))
                prefix, sep, relay = env['X4NET'].partition('-cmd:')
                seen.append((prefix + sep + ('RELAY' if sep else ''), Path(relay).read_text() if sep else None))
                raise RuntimeError('Stop before launch')

            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp, \
                    patch.object(service, 'fixture', return_value=([], [])), patch.object(service, 'HTTPServer'), \
                    patch.object(service, 'session_trace_args', return_value=['--trace-session']), \
                    patch.object(service.subprocess, 'run', capture_network), \
                    patch.object(service.subprocess, 'call', capture_network):
                with self.assertRaisesRegex(RuntimeError, 'Stop before launch|Web server did not start'):
                    service.run(identity, Path(tmp), Path(tmp) / 'out', 19310, name)
                script = '#!/bin/sh\nexec nc 127.0.0.1 19410\n' if name == 'jobs' else None
                if name == 'reader':
                    script = '#!/bin/sh\nexec nc 127.0.0.1 19310\n'
                self.assertEqual(seen, [(network, script)])

    def test_all_cards_are_local(self):
        seen, roots = set(), set()
        for name in service.CASES:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp)
                assets, steps = service.fixture(out, name, 19310)
                self.assertEqual((out / 'wifi.json').exists(), name != 'offline')
                self.assertIn('shot:server' if name == 'jobs' else 'shot:end', steps)
                for path, dest in assets:
                    if dest not in service.ROOTS:
                        continue
                    roots.add(dest)
                    doc = path / 'device.json'
                    if not doc.exists():
                        continue
                    if path.name == 'broken':
                        with self.assertRaises(ValueError):
                            json.loads(doc.read_text())
                        continue
                    data = doc.read_text()
                    seen.update(json.loads(data).get('events', {}))
                    for url in data.split('://')[1:]:
                        self.assertTrue(url.startswith(('10.0.2.2:19310/', '10.0.2.9:19310/')))
        self.assertEqual(roots, set(service.ROOTS))
        self.assertEqual(seen, {'book.downloaded', 'reader.open', 'reader.exit', 'reader.session', 'sleep.enter'})

    def test_http_contract(self):
        with service.HTTPServer(('127.0.0.1', 0), service.Handler) as server:
            server.calls = []
            threading.Thread(target=server.serve_forever, daemon=True).start()
            self.addCleanup(server.shutdown)
            for route, code in [('/error', 503), ('/download', 302), ('/cut', 200)]:
                client = http.client.HTTPConnection('127.0.0.1', server.server_port, timeout=3)
                with self.subTest(route=route):
                    client.request('POST', route, 'note', {'X-Check': 'value'})
                    response = client.getresponse()
                    self.assertEqual(response.status, code)
                    if route == '/cut':
                        with self.assertRaises(http.client.IncompleteRead):
                            response.read()
                    else:
                        response.read()
                    client.close()
                    call = server.calls[-1]
                    self.assertEqual((call['method'], call['path'], call['body']), ('POST', route, 'note'))
                    self.assertIn(('X-Check', 'value'), call['headers'])
            server.shutdown()

    def test_observation_faults(self):
        sample = dict(files={'/note': 'sha'}, shots=['image'], refreshes=[1, 2], triggers=[1, 2],
                      transactions=2, wire='wire', controller=['full'],
                      calls=[dict(method='GET', path='/feed', headers=[], body='')])
        service.compare('sample', sample, copy.deepcopy(sample))
        for key in sample:
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, key):
                service.compare('sample', sample, dict(sample, **{key: None}))
        for key in sample['calls'][0]:
            broken = copy.deepcopy(sample)
            broken['calls'][0][key] = 'wrong'
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, 'calls'):
                service.compare('sample', sample, broken)

    def test_boot_fields_do_not_mask_counter_time_or_payload_faults(self):
        line = b'{"e":"reader.open","id":"abcd0123-1","ts":1767258011,"vars":{"book":"a"}}\n'
        other = line.replace(b'abcd0123', b'1234abcd').replace(b'8011', b'8012')
        self.assertEqual(service.queue_bytes(line), service.queue_bytes(other))
        for changed in [line.replace(b'-1', b'-2'), line.replace(b'"a"', b'"b"')]:
            self.assertNotEqual(service.queue_bytes(line), service.queue_bytes(changed))
        for changed in [line + other, line.replace(b'abcd0123', b'123'), line.replace(b'8011', b'7999')]:
            with self.assertRaises(ValueError):
                service.queue_bytes(changed)

    def test_offline_session_uses_its_own_render_clock(self):
        # Two J5K/J5L offline captures, reduced to render samples and card fields.
        first = [(16797, 16293, 0x3fb2, 16), (30965, 30450, 0x7701, 30)]
        second = [(16713, 16211, 0x3f5f, 16), (29997, 29483, 0x733a, 29)]

        def replay(samples, seconds, *, start=1767258016, duration=None, end=None, change=None):
            events = (b'{"e":"reader.open","id":"662e3e3a-1","ts":1767258015}\n'
                      b'{"e":"reader.session","id":"662e3e3a-2","ts":1767258034,"vars":'
                      b'{"start_time":"%d","end_time":"%d","duration_seconds":"%d","end_progress_bp":"6600"}}\n'
                      b'{"e":"sleep.enter","id":"662e3e3a-3","ts":1767258034}\n'
                      b'{"e":"reader.exit","id":"662e3e3a-4","ts":1767258035}\n')
            times = (start, end if end is not None else start + seconds, duration if duration is not None else seconds)
            files = {
                '/.plugins/sample/events.jsonl': events % times,
                '/.crosspoint/reading_sessions.jsonl': b'{"start":1767258016,"secs":%d,"tz":0}\n' % seconds,
                '/other': b'unchanged',
            }
            if change:
                key, before, after = change
                self.assertIn(before, files[key])
                files[key] = files[key].replace(before, after)

            def command(args, **kwargs):
                if args[1] == 'run':
                    rows = []
                    trace = 'uc8279_refresh frames\n'
                    for guest, fw, millis, rtc in samples:
                        rows.append(json.dumps(dict(text='wait-log:Rendered page', guest_ms=guest, fw_ms=fw)))
                        for value in (0, rtc, 0, 9, 4, 1, 1, 26):
                            trace += f'i2c_recv recv(addr:0x68) data:0x{value:02d}\n'
                        trace += f'x11/a1 {millis:08x} x12/a2 {service.RTC + rtc:08x} x13/a3 00000000\n'
                    (out / 'panel.trace').write_text(trace)
                    (out / 'run').mkdir()
                    (out / 'run/run.jsonl').write_text('\n'.join(rows))
                    (out / 'run/console.jsonl').touch()
                else:
                    args[-1].write_bytes(files[args[-2]])

            entries = [dict(name=path[1:], isDir=False) for path in files]
            identity = dict(cli='cli', qemu='qemu', wire_plugin='wire')
            with tempfile.TemporaryDirectory() as tmp, patch.object(service, 'HTTPServer'), \
                    patch.object(service, 'session_trace_args', return_value=[]), \
                    patch.object(service.reference, 'wire', return_value=([], [], 0)), \
                    patch.object(service.subprocess, 'check_output', return_value=json.dumps(dict(entries=entries))), \
                    patch.object(service.subprocess, 'run', command):
                out = Path(tmp) / 'out'
                return service.run(identity, Path(tmp), out, 19301, 'offline')

        baseline = replay(first, 14)
        service.compare('offline', baseline, replay(second, 13))
        # Even a consistent card and queue cannot overrule the recorded interval.
        with self.assertRaisesRegex(ValueError, 'Session secs'):
            replay(second, 14)
        with self.assertRaisesRegex(ValueError, 'Session start'):
            replay(second, 13, start=1767258017,
                   change=('/.crosspoint/reading_sessions.jsonl', b'1767258016', b'1767258017'))
        for fault in (dict(start=1767258017), dict(duration=14), dict(end=1767258030)):
            with self.subTest(fault=fault), self.assertRaises(ValueError):
                replay(second, 13, **fault)
        queue = '/.plugins/sample/events.jsonl'
        for before, event in [(b'reader.session', b'reader.other'), (b'reader.exit', b'reader.session')]:
            with self.assertRaisesRegex(ValueError, 'Expected one queued'):
                replay(second, 13, change=(queue, before, event))
        for change in [(queue, b'6600', b'6601'), (queue, b'sleep.enter', b'sleep.other'),
                       (queue, b'}}', b'} }'), ('/.crosspoint/reading_sessions.jsonl', b'"tz":', b'"tz": '),
                       ('/other', b'unchanged', b'changed')]:
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, 'files'):
                service.compare('offline', baseline, replay(second, 13, change=change))

    def test_incomplete_budget_fails_even_if_both_images_agree(self):
        result = dict(calls=[dict(path='/push/0')], files={})
        with self.assertRaisesRegex(ValueError, 'unexpected requests'):
            service.validate('budget', result)
