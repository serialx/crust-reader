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
                prefix, sep, relay = env['X4NET'].partition('-cmd:')
                seen.append((prefix + sep + ('RELAY' if sep else ''), Path(relay).read_text() if sep else None))
                raise RuntimeError('Stop before launch')

            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp, \
                    patch.object(service, 'fixture', return_value=([], [])), patch.object(service, 'HTTPServer'), \
                    patch.object(service, 'session_trace_args', return_value=[]), \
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

    def test_incomplete_budget_fails_even_if_both_images_agree(self):
        result = dict(calls=[dict(path='/push/0')], files={})
        with self.assertRaisesRegex(ValueError, 'unexpected requests'):
            service.validate('budget', result)
