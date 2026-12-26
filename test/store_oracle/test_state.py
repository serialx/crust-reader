"""Freeze state loads, both save orders, retries and the live record on failure."""
from io import BytesIO
import lzma
from pathlib import Path
import unittest

from corpus import case, upgrades
from leaf_records import check, pack, run
from ordered import Difference, EVENT
from rows import DOMAINS, refusals
from test_oracle import files

PIN = Path(__file__).with_name('state.xz')
LOCK, UNLOCK, IO, RESERVE, FINISH = 10, 11, 12, 14, 36
PATH = '/.crosspoint/state.json'
WORDS = ('sleepLcgCount', 'sleepLcgState', 'sleepOverlayLcgCount', 'sleepOverlayLcgState')


def cases():
    record = dict(openEpubPath='a' * 95, readerActivityLoadCount=255,
                  lastSleepFromReader=True, showBootScreen=False)
    record.update(zip(WORDS, (65537, 4294967295, 131075, 2147483648)))

    def state(name, ops, data=record, backup=None):
        return name, case('state', data, ops, board='state', backup=backup)

    yield state('missing', 'load', None)
    yield state('broken', 'change load reader', b'{"a":')
    yield state('empty', 'change load save', {})
    yield state('old', 'change load load', dict(recentSleepImages=[1, 2]))
    for key in WORDS:
        yield state(key, 'change load save', {k: v for k, v in record.items() if k != key})
    for n in (0, 15, 16, 22, 23, 64, 2048):
        yield state(f'width-{n}', 'load clear load change load', dict(record, openEpubPath='x' * n))
    for fault in ('chunk', 'cut', 'read', 'openr'):
        yield state(fault, f'change load@{fault} load')
    yield state('backup-only', 'load save load', None, record)
    yield state('backup', 'load reader', backup=dict(openEpubPath='old'))
    for caller in ('reader', 'owner', 'save'):
        yield state(caller, f'load {caller} load')
        for fault in ('mkdir', 'openw', 'short', 'full', 'sync', 'close', 'rename1', 'rename2',
                      'rollback', 'remove'):
            yield state(f'{caller}-{fault}', f'load change {caller}@{fault} {caller} load')
    # State has no migration. Use a real upgrading sibling for the loader's
    # unlock and failed-resave contract, without inventing a state rewrite.
    yield 'migration', case('settings', upgrades()['settings'], 'load@rename2')


def capture():
    commands = list(cases())
    samples = {}
    for name, step, op, data, result in run(commands):
        samples[name, step] = list(EVENT.iter_unpack(data)), result
        yield name, step, op, data, result
    # Only state commands accept a second fault on an already failing I/O path.
    yield from run(list(refusals(commands[:-1], samples)))


def tag(name):
    value = 2166136261
    for byte in name.encode():
        value = (value ^ byte) * 16777619 & 0xffffffff
    return value


def snapshot(row):
    return [bytes.fromhex(p[6:].decode()) for p in row.rstrip(b'\n').split(b'\t') if p.startswith(b'field ')]


class State(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.samples = {}
        cls.faults = dict.fromkeys(DOMAINS, 0)
        with lzma.open(PIN) as stream:
            for name, step, op, data, result in capture():
                try:
                    check(stream, data, result)
                except Difference as error:
                    raise Difference(f'{name} step {step + 1}: {error}') from None
                events = list(EVENT.iter_unpack(data))
                if ':' not in name:
                    cls.samples[name, step] = events, result
                    continue
                fault = op.rpartition('@')[2]
                for key, kinds in DOMAINS.items():
                    if fault.startswith(key):
                        failed = [e[1] for e in events if e[0] in kinds and
                                  not (e[5] if e[0] in (1, 2, 3, 8) else e[3])]
                        if failed != [int(fault[len(key):])]:
                            raise Difference(f'{name}: wrong refusal position')
                        if key == 'cpp' and not result.startswith(b'fatal-new\t'):
                            raise Difference(f'{name}: fatal allocation returned')
                        cls.faults[key] += 1
            if stream.read(1):
                raise Difference('extra state record')

    def reject(self, events, changed, pos):
        def raw(seq):
            return b''.join(EVENT.pack(*e) for e in seq)
        with self.assertRaisesRegex(Difference, f'^event {pos + 1}$'):
            check(BytesIO(pack(raw(events), b'')), raw(changed), b'')

    def test_save_order(self):
        for caller in ('reader', 'owner', 'save'):
            events, _ = self.samples[caller, 1]
            finish = next(i for i, e in enumerate(events) if e[0] == FINISH)
            mkdir = next(i for i, e in enumerate(events) if e[:2] == (IO, tag('mkdir')))
            self.assertEqual(finish < mkdir, caller == 'reader')
            self.assertEqual((events[0][0], events[-1][0]), (LOCK, UNLOCK))
            self.assertEqual(sum(e[:2] == (IO, tag('rename')) for e in events), 2)
            swapped = events.copy()
            swapped[finish], swapped[mkdir] = swapped[mkdir], swapped[finish]
            self.reject(events, swapped, min(finish, mkdir))

    def test_refusal_and_reserve(self):
        self.assertEqual(self.faults, dict(str=4456, rust=101, cpp=84))
        events, _ = self.samples['width-2048', 0]
        pos = next(i for i, e in enumerate(events) if e[0] == RESERVE)
        self.reject(events, events[:pos] + events[pos + 1:], pos)

    def test_no_rewrite(self):
        for key in WORDS:
            _, row = self.samples[key, 1]
            self.assertTrue(snapshot(row)[WORDS.index(key) + 1] == b'0')
        for key, step in [('old', 2), ('reader', 0), ('empty', 1)]:
            events, row = self.samples[key, step]
            self.assertFalse(any(e[:2] == (IO, tag('mkdir')) for e in events))
            self.assertTrue(row.startswith(b'1\t'))
            self.reject(events, events + self.samples['save', 1][0], len(events))

    def test_live_after_failure(self):
        for caller in ('reader', 'owner', 'save'):
            for fault in ('short', 'full', 'sync', 'close', 'rename1', 'rename2', 'rollback'):
                key = caller + '-' + fault
                before, failed, retry, loaded = [self.samples[key, i][1] for i in range(1, 5)]
                self.assertTrue(snapshot(before) == snapshot(failed) == snapshot(retry) == snapshot(loaded))
                self.assertEqual(list(files(failed)), [PATH + '.bak' if fault == 'rollback' else PATH])
                self.assertEqual(list(files(retry)), [PATH])
        events, row = self.samples['migration', 0]
        self.assertTrue(row.startswith(b'1\t') and b'Failed to resave'.hex().encode() in row)
        self.assertEqual([e[0] for e in events if e[0] in (LOCK, UNLOCK)], [LOCK, UNLOCK] * 2)


if __name__ == '__main__':
    unittest.main()
