"""Session controls for the two lane-kit heap probes."""
import unittest
from unittest.mock import patch

from lane_kit import settled


class SettlementTests(unittest.TestCase):
    def tls(self, samples):
        events = []
        iterator = iter(samples)

        def do(*steps):
            name = steps[-1].split(':')[1]
            now, free, busy = next(iterator)
            events.append(dict(name=name, guest_ms=now, free=free, largest=30,
                               step='heap', busy=busy))

        def blocks(run, name):
            return [('esf_buf_alloc_dynamic', 2312)] if events[-1]['busy'] else []

        import json
        from unittest.mock import Mock
        run = Mock()
        path = Mock()
        path.__truediv__ = Mock(return_value=run)
        run.read_bytes.side_effect = lambda: '\n'.join(map(json.dumps, events)).encode()
        with patch.object(settled, 'blocks', blocks):
            settled.settle_tls(path, do)
        return [e['name'] for e in events]

    def test_missing_trace_cannot_prove_a_quiet_screen(self):
        from unittest.mock import MagicMock
        run = MagicMock()
        snapshot = (run / 'heaps' / 'tls.json')
        for raw in (b'{"traced":false}', b'{"traced":true,"missing":1}'):
            snapshot.read_bytes.return_value = raw
            with self.assertRaisesRegex(ValueError, 'incomplete allocation trace'):
                list(settled.blocks(run, 'tls'))

    def test_busy_and_unequal_probes_are_not_settled(self):
        marks = self.tls([(0, 10, True), (1, 10, True), (2, 10, False), (3, 20, False),
                          (4, 20, False), (5, 20, False)])
        self.assertEqual(marks, ['tls-in-flight', 'tls-probe-1', 'tls-probe-2',
                                 'tls-probe-3', 'tls-probe-4', 'tls'])

    def test_bound_and_frame_at_final_mark(self):
        for samples in [[(0, 10, True), (10001, 10, False)],
                        [(0, 10, True), (1, 10, False), (2, 10, False), (3, 10, True)]]:
            with self.assertRaisesRegex(ValueError, 'did not settle'):
                self.tls(samples)

    def test_challenge_must_precede_poll_and_draw_must_finish(self):
        events = [dict(step='shot', name=n, pixels_sha256=n, guest_ms=0)
                  for n in ('joined', 'sign-in', 'signed-in')]
        events += [dict(step='heap', name='sign-in', guest_ms=9000),
                   dict(step='heap', name='signed-in', guest_ms=30000)]
        paths = ['/login', '/poll', '/feed']
        with patch.object(settled, 'blocks', return_value=[]):
            settled.check_login(None, events, paths, True)
            for calls, ready in [(paths, False), (paths[::-1], True)]:
                with self.assertRaisesRegex(ValueError, 'expected login'):
                    settled.check_login(None, events, calls, ready)
            events[-1]['guest_ms'] = 40001
            with self.assertRaisesRegex(ValueError, 'within'):
                settled.check_login(None, events, paths, True)
            events[-1]['guest_ms'] = 30000
            events[1]['pixels_sha256'] = 'signed-in'
            with self.assertRaisesRegex(ValueError, 'must differ'):
                settled.check_login(None, events, paths, True)
        events[1]['pixels_sha256'] = 'sign-in'
        with patch.object(settled, 'blocks', return_value=[('xp_ui_plan_create', 148)]):
            with self.assertRaisesRegex(ValueError, 'draw still'):
                settled.check_login(None, events, paths, True)
