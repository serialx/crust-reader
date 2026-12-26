"""Pin the STORE4 owners through startup, mutation, failed reload and actual readers."""
from io import BytesIO
import lzma
import unittest

from ordered import Difference, EVENT
from leaf_records import check, pack
from rows import COPY, DOMAINS, DONE, PIN, SNAPSHOT, VIEW, capture
from test_oracle import files


def fields(result):
    return [part[6:] for part in result.rstrip(b'\n').split(b'\t') if part.startswith(b'field ')]


class Rows(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.samples = {}
        cls.faults = dict.fromkeys(DOMAINS, 0)
        cls.boot_failures = 0
        with lzma.open(PIN) as stream:
            for name, step, op, data, result in capture():
                try:
                    check(stream, data, result)
                except Difference as error:
                    raise Difference(f'{name} step {step + 1}: {error}') from None
                suffix = op.rpartition('@')[2]
                domain = next((key for key in DOMAINS if suffix.startswith(key)), None)
                if not domain:
                    if ':' not in name:
                        cls.samples[name, step] = list(EVENT.iter_unpack(data)), result
                    continue
                events = list(EVENT.iter_unpack(data))
                ordinal = int(suffix[len(domain):])
                failed = [e[1] for e in events if e[0] in DOMAINS[domain]
                          and not (e[5] if e[0] in (1, 2, 3, 8) else e[3])]
                if failed != [ordinal]:
                    raise Difference(f'{name}: missed refusal')
                if domain == 'cpp' and not result.startswith(b'fatal-new\t'):
                    raise Difference(f'{name}: native refusal returned')
                if op.startswith('boot@') and domain != 'cpp':
                    done = [e[1:3] for e in events if e[0] == DONE]
                    if [i for i, ok in done] != [0, 1, 2]:
                        raise Difference(f'{name}: skipped next load')
                    cls.boot_failures += int(not done[0][1] and done[2][1])
                cls.faults[domain] += 1
            if stream.read(1):
                raise Difference('extra STORE4 record')

    def test_refusals(self):
        self.assertEqual(self.faults, dict(str=5061, rust=1207, cpp=2))
        self.assertGreater(self.boot_failures, 40)

    def test_locked_reload_and_rewrite(self):
        events, result = self.samples['wifi-rewrite', 2]
        locks = [e[:2] for e in events if e[0] in (10, 11)]
        self.assertEqual(locks, [(10, 5), (10, 6), (11, 6), (11, 5)] * 2)
        self.assertEqual(result.count(b'\tio write/'), 1)
        self.assertEqual(events[-1][:3], (SNAPSHOT, 8, 1))
        self.assertEqual([len(x) // 2 for x in fields(result)[2::2]], [64, 64, 6, 7, 8, 9, 10, 11])
        events, result = self.samples['wifi-rewrite-failed', 0]
        self.assertEqual(events[-1][:3], (SNAPSHOT, 8, 1))
        self.assertTrue(b'\tio write/' in result and b' failed' in result)
        self.assertTrue(fields(result) == fields(self.samples['wifi-rewrite-failed', 2][1]))

    def test_reload_keeps_rows(self):
        for store, n in [('recent', 10), ('wifi', 8)]:
            for fault in ('short', 'damaged'):
                with self.subTest(store=store, fault=fault):
                    name = store + '-' + fault
                    events, result = self.samples[name, 2]
                    self.assertEqual(events[-1][:3], (SNAPSHOT, n, 0))
                    self.assertTrue(fields(result) == fields(self.samples[name, 0][1]))
                    self.assertTrue(files(result) == files(self.samples[name, 1][1]))
                    self.assertFalse(b'\tio write/' in result)
            self.assertTrue(fields(self.samples[store + '-chunk', 0][1]) == fields(self.samples[store + '-limit', 0][1]))
            self.assertEqual(self.samples[store + '-short', 4][0][-1][:3], (SNAPSHOT, 5, 1))

    def test_readers(self):
        events, result = self.samples['recent-limit', 1]
        for mode in (1, 2):
            self.assertEqual([e[2:4] for e in events if e[:2] == (VIEW, mode)],
                             [(i, j) for i in range(10) for j in range(4)])
        # Home, Library and the final observer agree on all four fields.
        values = fields(result)
        self.assertTrue(values[:40] == values[-40:])
        self.assertTrue([value for i, value in enumerate(values[40:90]) if i % 5 != 4] == values[:40])
        events, _ = self.samples['wifi-limit', 1]
        self.assertEqual([e[3] for e in events if e[:2] == (VIEW, 5)], [0, 1])
        self.assertEqual([e[3] for e in events if e[:2] == (VIEW, 6)], [3] + [1] * 7)

    def reject(self, events, changed, pos):
        def encode(seq):
            return b''.join(EVENT.pack(*e) for e in seq)
        with self.assertRaisesRegex(Difference, f'^event {pos + 1}$'):
            check(BytesIO(pack(encode(events), b'')), encode(changed), b'')

    def test_reversed_locks(self):
        events, _ = self.samples['wifi-limit', 0]
        changed = events.copy()
        a, b = [i for i, e in enumerate(events) if e[0] == 10][:2]
        changed[a], changed[b] = changed[b], changed[a]
        self.reject(events, changed, a)

    def test_copy_before_reserve(self):
        events, _ = self.samples['recent-start', 0]
        self.assertEqual([e[1:3] for e in events if e[0] == COPY],
                         [(i, j) for i in range(10) for j in range(4)])
        reserve = next(i for i, e in enumerate(events) if e[0] == 14 and e[2] == 10 and e[-1] > 1)
        copy = next(i for i, e in enumerate(events) if e[0] == COPY)
        self.assertLess(reserve, copy)
        changed = events.copy()
        changed.insert(reserve, changed.pop(copy))
        self.reject(events, changed, reserve)

    def test_reordered_release(self):
        events, _ = self.samples['recent-reload', 2]
        changed = events.copy()
        a, b = [i for i, e in enumerate(events) if e[0] == 9][:2]
        changed[a], changed[b] = changed[b], changed[a]
        self.reject(events, changed, a)

    def test_lost_network(self):
        events, result = self.samples['wifi-short', 2]
        self.assertEqual(events[-1][:3], (SNAPSHOT, 8, 0))
        self.reject(events, events[:-1] + [(SNAPSHOT, 7, 0, 0, 0, 0)], len(events) - 1)
        # A wrong survivor at unchanged count must also fail.
        data = b''.join(EVENT.pack(*e) for e in events)
        parts = result.rstrip(b'\n').split(b'\t')
        parts[-4:-2], parts[-2:] = parts[-2:], parts[-4:-2]
        with self.assertRaisesRegex(Difference, '^result$'):
            check(BytesIO(pack(data, result)), data, b'\t'.join(parts) + b'\n')


if __name__ == '__main__':
    unittest.main()
