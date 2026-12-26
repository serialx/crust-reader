"""Pin parser lifetimes and codec calls without recording any payloads."""
from io import BytesIO
import lzma
from pathlib import Path
import unittest

from corpus import KEY as SYNTHETIC, case, hidden, seeds, upgrades
from ordered import Difference, EVENT
from leaf_records import check, pack, run
from test_oracle import document, files

PIN = Path(__file__).with_name('leaves.xz')
INIT, DESTROY, READ, WRITE, SCRATCH, MAC, KEY, ENCODE, QUERY, DECODE, RESIZED = range(25, 36)
LOCK, UNLOCK, RESIZE = 10, 11, 17
WIDTHS = (0, 1, 5, 6, 7, 23, 47, 48, 49, 95, 96, 97)


def plain(n):
    return bytes(33 + (13 * i) % 90 for i in range(n))


def cases():
    data = seeds()
    for store in ('settings', 'state', 'ko'):
        yield store, case(store, data[store], 'load owner')
        yield store + '-bad', case(store, b'{"a":', 'load')
    for store in ('settings', 'ko', 'opds'):
        old = upgrades()[store]
        if store == 'ko':
            old.update(cfgVersion=3, serverType=1, syncBehavior=1)
        yield store + '-upgrade', case(store, old, 'load load')
        yield store + '-fail', case(store, old, 'load@rename2')
    yield 'pair', case('settings', None, 'pair')
    # Raw escape lengths, not decoded text lengths, determine scratch.
    escaped = b'{"hidden":"' + b'\\u0024' * 22 + b'"}'
    yield 'scratch', case('settings', escaped, 'load@rust0 load@rust1 load')
    for n in WIDTHS:
        row = dict(password_obf=hidden(plain(n)))
        yield f'width-{n}', case('opds', dict(servers=[row]))
    for fault in ('query', 'decode', 'invalid', 'valid'):
        encoded = '!' if fault == 'invalid' else hidden(plain(49))
        op = 'load@' + fault if fault in ('query', 'decode') else 'load'
        for store in ('ko', 'opds', 'wifi'):
            row = dict(password_obf=encoded, password=plain(17).decode())
            value = {'ko': dict(cfgVersion=3, serverType=1, syncBehavior=1, **row), 'opds': dict(servers=[row]),
                     'wifi': dict(credentials=[row])}[store]
            yield store + '-' + fault, case(store, value, op)
    yield 'encode-fail', case('opds', data['opds'], 'load save@encode')
    for n in (1, 64, 65):
        yield f'limit-{n}', case('lcp', dict(passphrases=[dict(provider='fixture', key_obf=hidden(plain(n)))]), 'load')
    yield 'identity', case('device', data['device'], 'load load@decode')
    yield 'identity-refuse', case('device', data['device'], 'load@rust2')
    yield 'browser', case('opds', data['opds'], 'reload reload@rust1')


def capture():
    return run(list(cases()), '--leaves')


def only(events, *kinds):
    return [e for e in events if e[0] in kinds]


class Leaves(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.samples = {}
        with lzma.open(PIN) as stream:
            for name, step, _, data, result in capture():
                try:
                    check(stream, data, result)
                except Difference as error:
                    raise Difference(f'{name} step {step + 1}: {error}') from None
                cls.samples[name, step] = list(EVENT.iter_unpack(data)), result
            if stream.read(1):
                raise Difference('extra leaf record')

    def reject(self, events, pos, replacement=None):
        def encode(seq):
            return b''.join(EVENT.pack(*e) for e in seq)
        changed = events.copy()
        if replacement is None:
            del changed[pos]
        else:
            changed[pos] = replacement
        with self.assertRaisesRegex(Difference, f'^event {pos + 1}$'):
            check(BytesIO(pack(encode(events), b'')), encode(changed), b'')

    def test_load_lifetime(self):
        for store in ('settings', 'ko', 'state'):
            events, _ = self.samples[store, 0]
            self.assertEqual([e[0] for e in only(events, LOCK, INIT, READ, SCRATCH, DESTROY, UNLOCK)],
                             [LOCK, INIT, READ, SCRATCH, SCRATCH, DESTROY, UNLOCK])
            bad, _ = self.samples[store + '-bad', 0]
            self.assertEqual([e[0] for e in only(bad, LOCK, INIT, READ, SCRATCH, DESTROY, UNLOCK)],
                             [LOCK, INIT, READ, DESTROY, UNLOCK])
        first, result = self.samples['scratch', 0]
        self.assertEqual(only(first, SCRATCH)[0][1:3], (0, 133))
        self.assertTrue(result.startswith(b'0\t'))
        second, result = self.samples['scratch', 1]
        self.assertTrue(result.startswith(b'1\t'))
        self.assertEqual([e[1] for e in only(second, SCRATCH)], [0, 1])
        self.reject(second, next(i for i, e in enumerate(second) if e[:2] == (SCRATCH, 1)))

    def test_unlock_before_migration(self):
        for store in ('settings', 'ko', 'opds'):
            for suffix in ('-upgrade', '-fail'):
                events, _ = self.samples[store + suffix, 0]
                self.assertEqual([e[0] for e in only(events, LOCK, READ, UNLOCK, WRITE)],
                                 [LOCK, READ, UNLOCK, LOCK, WRITE, UNLOCK])
                unlock = next(i for i, e in enumerate(events) if e[0] == UNLOCK)
                self.reject(events, unlock, events[unlock + 1])
            self.assertFalse(only(self.samples[store + '-upgrade', 1][0], WRITE))
        pair, _ = self.samples['pair', 0]
        positions = [i for i, e in enumerate(pair) if e[0] == WRITE]
        a, b = positions
        self.reject(pair, a, pair[b])

    def test_chunks_and_mac(self):
        for n in WIDTHS:
            load, result = self.samples[f'width-{n}', 0]
            save, output = self.samples[f'width-{n}', 1]
            self.assertEqual([e[1] for e in only(load + save, MAC)], [6] if n else [])
            self.assertTrue(all(e[1] == 6 for e in only(load + save, KEY)))
            self.assertTrue(b'field ' + plain(n).hex().encode() in result.rstrip(b'\n').split(b'\t'))
            self.assertTrue(document(output)['servers'][0]['password_obf'] == hidden(plain(n)))
            chunks = [min(48, n - i) for i in range(0, n, 48)]
            self.assertEqual([e[1] for e in only(save, ENCODE)], chunks)
            for i, e in enumerate(save):
                if e[0] == ENCODE:
                    self.assertEqual((save[i + 1][0], save[i + 1][2]), (3, e[3]))
            if n:
                self.assertIn((n + 2) // 3 * 4, [e[2] for e in only(save, 2)])
        first = next(i for i, e in enumerate(save) if e[0] == ENCODE)
        self.assertEqual([e[0] for e in save[first - 2:first + 2]], [2, KEY, ENCODE, 3])
        for pos in (first - 2, first - 1, first, first + 1):
            self.reject(save, pos)
        # Change a key byte. A different value with identical call sizes
        # must fail the result comparison, even if both codec halves agree.
        wrong = hidden(plain(n), bytes([SYNTHETIC[0] ^ 1]) + SYNTHETIC[1:]).encode().hex().encode()
        changed = output.replace(hidden(plain(n)).encode().hex().encode(), wrong, 1)
        raw = b''.join(EVENT.pack(*e) for e in save)
        with self.assertRaisesRegex(Difference, '^result$'):
            check(BytesIO(pack(raw, output)), raw, changed)

    def test_query_resize_decode(self):
        for n in WIDTHS[1:]:
            events, _ = self.samples[f'width-{n}', 0]
            order = only(events, QUERY, RESIZE, RESIZED, DECODE, KEY)
            self.assertEqual([e[0] for e in order], [QUERY, RESIZE, RESIZED, DECODE, RESIZE, RESIZED, KEY])
            self.assertEqual([e[1] for e in only(events, RESIZE)], [n, n])
            self.assertEqual((order[0][2], order[0][3], order[3][2], order[3][3]), (0, n, n, n))
        for kind in (QUERY, RESIZE, DECODE, RESIZED):
            self.reject(events, next(i for i, e in enumerate(events) if e[0] == kind))
        self.assertEqual([e[0] for e in only(self.samples['limit-65', 0][0], QUERY, RESIZE, DECODE)], [QUERY])
        self.assertEqual([e[1] for e in only(self.samples['opds-decode', 0][0], RESIZE)], [49, 0])
        identity, _ = self.samples['identity', 0]
        self.assertEqual([e[2] for e in only(identity, SCRATCH) if e[1] == 2], [64, 64])
        self.reject(identity, next(i for i, e in enumerate(identity) if e[:2] == (SCRATCH, 2)))

    def test_failed_codec_steps(self):
        failed, result = self.samples['encode-fail', 1]
        self.assertFalse(only(failed, WRITE))
        self.assertTrue(result.startswith(b'0\t'))
        self.assertTrue(files(self.samples['encode-fail', 0][1]) == files(result))
        pos = next(i for i, e in enumerate(failed) if e[0] == ENCODE)
        self.assertEqual(failed[pos][4], 2**32 - 44)
        self.reject(failed, pos, (*failed[pos][:4], 0, 0))
        refused, result = self.samples['identity-refuse', 0]
        self.assertTrue(result.startswith(b'memory\t'))
        self.assertFalse(only(refused, DECODE, WRITE))
        self.assertFalse([e for e in only(refused, SCRATCH) if e[1] == 2])
        self.assertTrue(self.samples['browser', 1][1].startswith(b'memory\t'))

    def test_legacy(self):
        for store in ('ko', 'opds', 'wifi'):
            for fault in ('query', 'decode', 'invalid', 'valid'):
                events, result = self.samples[store + '-' + fault, 0]
                length = 49 if fault == 'valid' else 17
                self.assertTrue(b'field ' + plain(length).hex().encode() in result.rstrip(b'\n').split(b'\t'))
                self.assertEqual(len(only(events, WRITE)), int(fault != 'valid' or store == 'wifi'))
                if fault == 'decode':
                    self.reject(events, next(i for i, e in enumerate(events) if e[0] == WRITE))


if __name__ == '__main__':
    unittest.main()
