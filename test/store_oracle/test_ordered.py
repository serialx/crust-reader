"""Exercise the ordered comparator without printing fixture bytes on failures."""
from io import BytesIO
import lzma
from pathlib import Path
import subprocess
import tempfile
import unittest

from corpus import case, seeds
from ordered import COUNT, Difference, EVENT, OUT, PIN, check, record


def pack(events):
    return BytesIO(COUNT.pack(len(events)) + b''.join(EVENT.pack(*event) for event in events))


class Ordered(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dir = tempfile.TemporaryDirectory(dir=OUT)
        cls.addClassCleanup(cls.dir.cleanup)
        cls.commands = Path(cls.dir.name) / 'commands'
        cls.commands.write_text(case('wifi', seeds()['wifi'], 'load') + '\n')
        path = cls.commands.with_name('trace')
        subprocess.run([OUT / 'candidate', '--trace', path], input=cls.commands.read_bytes(),
                       stdout=subprocess.DEVNULL, check=True)
        with path.open('rb') as stream:
            cls.events = list(EVENT.iter_unpack(record(stream)))
            if stream.read(1):
                raise ValueError('extra command')

    def test_live(self):
        self.assertEqual(check(self.commands, pack(self.events), pack(self.events)), (len(self.events), 0))
        kinds = [e[0] for e in self.events]
        self.assertTrue({6, 9, 10, 11, 12, 13, 14, 15} <= set(kinds))
        locks = [(e[0], e[1]) for e in self.events if e[0] in (10, 11)]
        self.assertEqual(locks, [(10, 5), (10, 6), (11, 6), (11, 5)])

    def test_equal_counts_swapped(self):
        changed = self.events.copy()
        a, b = [i for i, e in enumerate(changed) if e[0] in (6, 7, 8)][:2]
        changed[a], changed[b] = changed[b], changed[a]
        with self.assertRaisesRegex(Difference, f'event {a + 1}$'):
            check(self.commands, pack(self.events), pack(changed))

    def test_skipped_reserve(self):
        changed = self.events.copy()
        i = next(i for i, e in enumerate(changed) if e[0] == 14)
        del changed[i]
        with self.assertRaisesRegex(Difference, f'event {i + 1}$'):
            check(self.commands, pack(self.events), pack(changed))

    def test_truncated_and_trailing(self):
        for stream in (BytesIO(b''), BytesIO(COUNT.pack(1)), BytesIO(pack(self.events).getvalue() + b'x')):
            with self.assertRaises(Difference):
                check(self.commands, pack(self.events), stream)

    def test_pinned_coverage(self):
        # Verify that each requested refusal is present in the recorded domain and ordinal.
        observed = set()
        with lzma.open(PIN) as stream, (OUT / 'commands').open('rb') as source:
            from ordered import digest
            self.assertEqual(stream.readline(), digest(OUT / 'commands'))
            for line, command in enumerate(source, 1):
                for op in command.split()[4:]:
                    data = record(stream)
                    fault = op.partition(b'@')[2]
                    for name, kinds in ((b'cpp', (4,)), (b'rust', (6, 7, 8)), (b'str', (1, 2, 3))):
                        if fault.startswith(name):
                            target = int(fault[len(name):])
                            failed = [e for e in EVENT.iter_unpack(data) if e[0] in kinds and
                                      not (e[5] if e[0] in (1, 2, 3, 8) else e[3])]
                            self.assertEqual([e[1] for e in failed], [target], f'line {line}')
                            observed.add(name)
            self.assertFalse(stream.read(1))
        self.assertEqual(len(observed), 3)


if __name__ == '__main__':
    unittest.main()
