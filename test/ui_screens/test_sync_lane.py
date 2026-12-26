"""The loopback script and comparison must fail closed on bad evidence."""
from copy import deepcopy
from http.client import HTTPConnection, IncompleteRead
import unittest

import sync_lane as lane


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
