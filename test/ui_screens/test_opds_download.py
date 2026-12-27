"""Host checks for the OPDS transfer script and the guest-paced HTTP body."""
import errno
import io
import json
import os
import sys
import tempfile
import unittest
from http.client import HTTPConnection, RemoteDisconnected
from pathlib import Path
from unittest.mock import Mock, patch

import opds_download as opds


class DownloadTests(unittest.TestCase):
    def test_slot_ports(self):
        with patch.dict(os.environ, clear=True):
            self.assertEqual(opds.resolve_port(), 18080)
            self.assertEqual([opds.resolve_port(slot=i) for i in range(1, 13)], list(range(18080, 18092)))
            for port, slot in [(0, 2), (65535, 2), (18080, 0), (18080, 'bad')]:
                with self.subTest(port=port, slot=slot), self.assertRaises(ValueError):
                    opds.resolve_port(port, slot)
        with patch.dict(os.environ, OPDS_PORT='18739', EMULATOR_SLOT='3'):
            self.assertEqual(opds.resolve_port(), 18741)
            self.assertEqual(opds.resolve_port(19000, 2), 19001)

    def test_busy_slot_names_the_port_without_retry(self):
        busy = OSError(errno.EADDRINUSE, 'address already in use')
        with patch.object(opds.HTTPServer, 'server_bind', side_effect=busy) as bind:
            with self.assertRaisesRegex(RuntimeError, 'port 18740 .*busy'):
                opds.serve('book', [], b'', None, None, opds.resolve_port(18739, 2))
            bind.assert_called_once()
        with self.assertRaises(ValueError):
            opds.serve('book', [], b'', None, None, 0)

    def test_slot_port_reaches_server_card_and_guest_for_both_counts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            identity = dict(cli=__file__, qemu=__file__, release_version='0.10.1',
                            cli_sha256=opds.capture.sha(__file__), qemu_sha256=opds.capture.sha(__file__))
            opds.capture.save(root / 'identity.json', identity)
            args = ['opds_download.py', '--build', tmp, '--out', tmp, '--machines', 'x3', '--dark', '0',
                    '--cases', 'book', '--emulator-identity', str(root / 'identity.json'),
                    '--port', '18739', '--slot', '2']

            def serve(case, calls, epub, monitor, log, port):
                self.assertEqual(port, 18740)
                calls.extend(opds.CALLS[case])
                return Mock(error=None)

            def emulate(cmd, build, out, *args, env):
                config = json.loads((out / 'config/opds.json').read_text())
                self.assertEqual(config['servers'][0]['url'], 'http://10.0.2.2:18740/opds')
                self.assertIn('10.0.2.2:18740-guest-http', env['X4NET'])
                (out / 'run').mkdir()
                (out / 'run/console.jsonl').write_text(f'Downloaded {len(opds.book())} bytes')
                return 0

            marks = [dict(step='mark', name=name, panel_refreshes=count) for name, count in
                     [('before-details', 1), ('after-details', 3), ('before-downloaded', 4), ('after-downloaded', 7)]]
            with patch.object(sys, 'argv', args), patch.object(opds, 'serve', serve), \
                    patch.object(opds.fault, 'run_with_breakpoint', emulate), \
                    patch.object(opds, 'files35', return_value=[('/.crosspoint/opds.json', b'{}', set())]), \
                    patch.object(opds.capture, 'records', return_value=marks):
                self.assertEqual(opds.main(), 0)
                files, = root.rglob('files.json')
                self.assertEqual(json.loads(files.read_text()), {'/.crosspoint/opds.json': opds.sha256(b'{}').hexdigest()})

    def test_cancel_waits_for_download_paint(self):
        log = Mock()
        log.read_bytes.side_effect = [b'mark:before-downloaded', b'mark:download-painted']
        with patch.object(opds.time, 'sleep') as delay:
            opds.wait_for_download_paint(log)
        delay.assert_called_once()
        with patch.object(opds.time, 'monotonic', side_effect=[0, 11]):
            with self.assertRaisesRegex(RuntimeError, 'Missing download paint'):
                opds.wait_for_download_paint(log)

    def test_unsupported_emulator(self):
        for identity in ({}, {'release_version': '0.9.9'}, {'release_version': '0.10.0'}):
            with self.subTest(identity=identity), self.assertRaisesRegex(ValueError, 'eink-qemu 0.10.1'):
                opds.run(None, identity, None, 'x3', 0, 'book', None)

    def test_child_network(self):
        with patch.dict(os.environ, X4NET='inherited'), tempfile.TemporaryDirectory() as work:
            for case in opds.CASES:
                with self.subTest(case=case):
                    env = opds.network_env(case, 12345, work)
                    target = 'guest-http'
                    if case == 'cancel':
                        relay = Path(work) / 'relay'
                        target = f'cmd:{relay}'
                        self.assertEqual(relay.read_text(), '#!/bin/sh\nexec nc 127.0.0.1 12345\n')
                        self.assertTrue(os.access(relay, os.X_OK))
                    self.assertEqual(env['X4NET'],
                                     f'-nic user,model=esp32_wifi,restrict=on,guestfwd=tcp:10.0.2.2:12345-{target}')
                    self.assertEqual(os.environ['X4NET'], 'inherited')

    def test_serial_responses_do_not_wait_for_guest(self):
        calls = []
        server = opds.serve('book', calls, opds.book(), None, None)
        try:
            for path in opds.CALLS['book']:
                client = HTTPConnection(*server.server_address, timeout=5)
                try:
                    client.request('GET', path)
                    response = client.getresponse()
                    self.assertEqual(response.status, 200)
                    self.assertTrue(response.will_close)
                    self.assertEqual(len(response.read()), int(response.getheader('Content-Length')))
                finally:
                    client.close()
        finally:
            server.shutdown()
            server.server_close()
        self.assertIsNone(server.error)
        self.assertEqual(calls, opds.CALLS['book'])

    def test_server_records_handler_errors(self):
        server = opds.serve('book', [], opds.book(), None, None)
        with patch.object(opds, 'feed', side_effect=ValueError):
            client = HTTPConnection(*server.server_address, timeout=5)
            try:
                client.request('GET', '/opds')
                with self.assertRaises(RemoteDisconnected):
                    client.getresponse()
            finally:
                client.close()
                server.shutdown()
                server.server_close()
        self.assertIsInstance(server.error, ValueError)

    def test_cancel_pacing(self):
        # A slow poll must not make later writes catch up in a burst.
        events = []
        clock = 0

        def poll(_):
            nonlocal clock
            clock += 350_000_000 if not clock else 100_000_000

        class Writer:
            def write(self, data):
                events.append((clock // 1_000_000, len(data)))
                if len(events) == 4:
                    raise BrokenPipeError

        body = opds.book() + bytes(128 * 1024)
        at = (len(body) + 19) // 20

        def back():
            self.assertEqual(sum(n for _, n in events), at)
            return clock >= 1_250_000_000

        with patch.object(opds.time, 'sleep', poll):
            opds.send_cancel_body(Writer(), body, lambda: clock, back)
        self.assertEqual(events, [(0, 1024), (850, at - 1024), (1250, 64), (1350, 64)])
        self.assertLess((at - 1) * 100 // len(body), 5)
        self.assertEqual(at * 100 // len(body), 5)

    def test_missing_back_stays_at_five_percent(self):
        clock = iter(range(0, 100_000_000_000, 1_000_000_000))
        writer = io.BytesIO()
        with self.assertRaisesRegex(RuntimeError, 'Missing Back'):
            opds.send_cancel_body(writer, bytes(128 * 1024), lambda: next(clock), lambda: False)
        self.assertEqual(writer.tell(), (128 * 1024 + 19) // 20)

    def test_missing_cancel_fails(self):
        clock = iter(range(0, 100_000_000_000, 1_000_000_000))
        with self.assertRaisesRegex(RuntimeError, 'did not close'):
            opds.send_cancel_body(io.BytesIO(), bytes(128 * 1024), lambda: next(clock), lambda: True)

    def test_terminal_events(self):
        for case in opds.CASES:
            with self.subTest(case=case):
                script = opds.steps(case).split('mark:before-downloaded')[1].split('shot:downloaded')[0]
                self.assertEqual('press:back' in script, case == 'cancel')
                self.assertEqual('mark:download-painted' in script, case == 'cancel')
                self.assertEqual(script.count('wait-log:OpdsBookBrowser bands='), 4 if case == 'cancel' else 1)
                event = {'failed': 'Download failed:', 'license': 'LCP license fetch failed'}.get(
                    case, 'wolfSSL GET: .*/opds')
                self.assertIn(f'wait-log:{event}\nwait-log:OpdsBookBrowser bands=\nwait-quiet:2', script)
