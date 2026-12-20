"""Host checks for the OPDS transfer script and the guest-paced HTTP body."""
import io
import unittest
from http.client import HTTPConnection, RemoteDisconnected
from unittest.mock import Mock, patch

import opds_download as opds


class DownloadTests(unittest.TestCase):
    def test_early_get_waits_for_download_paint(self):
        log = Mock()
        log.read_bytes.side_effect = [b'mark:before-downloaded', b'mark:download-painted']
        with patch.object(opds.time, 'sleep') as delay:
            opds.wait_for_download_paint(log)
        delay.assert_called_once()
        with patch.object(opds.time, 'monotonic', side_effect=[0, 11]):
            with self.assertRaisesRegex(RuntimeError, 'Missing download paint'):
                opds.wait_for_download_paint(log)

    def test_reload_resumes_guest_on_error(self):
        calls = ['/opds', opds.BOOK]
        server = opds.serve('book', calls, opds.book(), None, None)
        with patch.object(opds, 'guest_monitor') as monitor, patch.object(opds, 'feed', side_effect=ValueError):
            query = monitor.return_value.__enter__.return_value
            query.return_value = {'running': True}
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
        self.assertEqual([call.args[0] for call in query.call_args_list], ['query-status', 'stop', 'cont'])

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

        with patch.object(opds.time, 'sleep', poll):
            opds.send_cancel_body(Writer(), bytes(128 * 1024), lambda: clock)
        self.assertEqual(events, [(0, 1024), (850, 7168), (950, 64), (1050, 64)])

    def test_missing_cancel_fails(self):
        clock = iter(range(0, 100_000_000_000, 1_000_000_000))
        with self.assertRaisesRegex(RuntimeError, 'did not close'):
            opds.send_cancel_body(io.BytesIO(), bytes(128 * 1024), lambda: next(clock))

    def test_terminal_events(self):
        for case in opds.CASES:
            with self.subTest(case=case):
                script = opds.steps(case).split('mark:before-downloaded')[1].split('shot:downloaded')[0]
                self.assertEqual('press:back' in script, case == 'cancel')
                self.assertEqual('wait-log:OpdsBookBrowser bands=\nmark:download-painted' in script,
                                 opds.BOOK in opds.CALLS[case])
                event = {'failed': 'Download failed:', 'license': 'LCP license fetch failed'}.get(
                    case, 'wolfSSL GET: .*/opds')
                self.assertIn(f'wait-log:{event}\nwait-log:OpdsBookBrowser bands=\nwait-quiet:2', script)
