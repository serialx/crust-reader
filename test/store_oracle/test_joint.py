"""Compare startup and lock-held reads with the J5D trace without logging payloads."""
from hashlib import sha256
import lzma
from pathlib import Path
import subprocess
import tempfile
import unittest

from corpus import case, payload, seeds, upgrades
from ordered import Difference, EVENT, OUT, record

PIN = Path(__file__).with_name('joint.xz')


def capture():
    docs = seeds()
    files = ' '.join(payload(docs[name]) for name in ('tokens', 'lcp'))
    scenarios = [f"keys joint {payload(docs['opds'])} {files} {i}" for i in range(-1, 3)]
    scenarios += [f"keys joint {payload(upgrades()['opds'])} {files} -1",
                  case('opds', docs['opds'], 'blocked')]
    with tempfile.TemporaryDirectory(dir=OUT) as temp:
        path = Path(temp) / 'events'
        output = subprocess.check_output([OUT / 'candidate', '--trace', path],
                                         input=('\n'.join(scenarios) + '\n').encode())
        records = output.splitlines(keepends=True)
        if len(records) != len(scenarios):
            raise Difference('missing joint result')
        with path.open('rb') as stream:
            result = [(list(EVENT.iter_unpack(record(stream))), sha256(row).digest()) for row in records]
            if stream.read(1):
                raise Difference('extra joint result')
            return result


def verify(expected, actual):
    for i, (a, b) in enumerate(zip(expected, actual), 1):
        if a != b:
            raise Difference(f'event {i}')
    if len(expected) != len(actual):
        raise Difference(f'event {min(len(expected), len(actual)) + 1}')


class Joint(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows = capture()

    def test_j5d(self):
        with lzma.open(PIN) as stream:
            for i, (events, digest) in enumerate(self.rows):
                with self.subTest(scenario=i):
                    verify(list(EVENT.iter_unpack(record(stream))), events)
                    self.assertEqual(stream.read(32), digest)
            self.assertEqual(stream.read(1), b'')

    def test_boot(self):
        for refused, (events, _) in enumerate(self.rows[:4], -1):
            self.assertEqual([(e[1], e[2]) for e in events if e[0] == 20],
                             [(i, int(i != refused)) for i in range(3)] + [(i, 1) for i in range(3)])
            self.assertEqual([e[1] for e in events if e[0] == 6 and not e[3]], [0] if refused >= 0 else [])

    def test_blocked(self):
        events = self.rows[-1][0]
        self.assertEqual([e[1:3] for e in events if e[0] == 21], [(0, 0)] * 2 + [(1, 1)] * 3)
        self.assertIn([10, 21, 11, 21], [[e[0] for e in events[i:i + 4]] for i in range(len(events))])

    def test_swapped_loads(self):
        events = self.rows[0][0]
        a, b, c = [i for i, e in enumerate(events) if e[0] == 19][:3]
        # Keep positional markers fixed as they would be in edited setup.
        swapped = events[:a + 1] + events[b + 1:c - 1] + events[b - 1:b + 1] + events[a + 1:b - 1] + events[c - 1:]
        first = next(i for i, pair in enumerate(zip(events, swapped), 1) if pair[0] != pair[1])
        with self.assertRaisesRegex(Difference, f'event {first}$'):
            verify(events, swapped)

    def test_skipped_reserve(self):
        events = self.rows[0][0]
        i = next(i for i, e in enumerate(events) if e[0] == 14 and e[1] == 0)
        with self.assertRaisesRegex(Difference, f'event {i + 1}$'):
            verify(events, events[:i] + events[i + 1:])


if __name__ == '__main__':
    unittest.main()
