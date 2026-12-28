"""Only guest-generated clock and random fields may vary in a stock capture."""
from contextlib import ExitStack, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import tempfile
import unittest

import stored_card as card
from session_clock import RTC


class StoredCardTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.case = Path(temp.name)
        (self.case / 'run').mkdir()
        (self.case / 'run/run.jsonl').write_text('{"guest_ms":45000}\n')
        self.log = StringIO()
        stack = ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(redirect_stdout(self.log))

    def result(self, entries, group='other'):
        raw = card.inventory([(path, data, set()) for path, data in [('/book', b'book'), *entries]], self.case)
        return card.compared(self.case, dict(name='case', group=group, card_files=raw))

    def test_receipt_without_an_image_still_compares_every_file(self):
        run = dict(name='case', group='other', artifact_dir='.', card_files={'/book': card.digest(b'book')})
        for files in [{}, {'/book': card.digest(b'books')}, dict(run['card_files'], extra=card.digest(b''))]:
            with self.assertRaises(ValueError):
                card.compare(self.case, run, self.case, dict(run, card_files=files))
        with self.assertRaisesRegex(ValueError, 'Duplicate'):
            card.inventory([('/book', b'a', set()), ('/book', b'b', set())])

    def test_seed_changes_only_four_fat_bytes(self):
        # A root directory and one short file in the next cluster.
        image = self.case / 'seed.img'
        data = bytearray(5 * 512)
        data[454] = 1
        data[512 + 82:512 + 87] = b'FAT32'
        for offset, value in [(12, 2), (13, 1), (14, 1), (16, 1), (36, 1), (44, 2)]:
            data[512 + offset] = value
        at = 3 * 512
        data[at:at + 11] = b'BOOK    TXT'
        data[at + 21:at + 29] = bytes.fromhex('00 11223344 0300 01')
        data[4 * 512] = 42
        image.write_bytes(data)
        self.assertEqual(card.inventory(card.image_files(image, seed_mtime=card.MTIME)),
                         {'/BOOK.TXT': card.digest(b'*')})
        data[at + 22:at + 26] = bytes.fromhex('00002158')
        self.assertEqual(image.read_bytes(), data)

    def test_no_library_or_sleep_exceptions(self):
        for path in ('/.crosspoint/library.idx', '/.crosspoint/sleep_2917410776.bmp'):
            data = bytes(1152)
            ref = self.result([(path, data)])
            for fault in [[], [(path, data[:-1] + b'x')], [(path + '1', data)]]:
                self.assertNotEqual(ref, self.result(fault))

    def test_screenshot_sequence_and_count(self):
        generic = '/screenshots/screenshot-'
        reader = '/screenshots/Book/Book_ch2_p1_25pct_'

        def shot(n, prefix=generic, data=b'bmp'):
            return f'{prefix}{n}.bmp', data

        ref = self.result([shot(9), shot(10), shot(15, reader)])
        self.assertEqual(ref, self.result([shot(27), shot(22), shot(32, reader)]))
        for fault in [[], [shot(9), shot(15, reader)], [shot(9), shot(10), shot(15, reader, b'bmq')],
                      [shot(9), shot(10), shot(15, reader.replace('p1', 'p2'))],
                      [shot(9), shot(10), shot(15, reader.replace('Book/', 'Other/'))]]:
            self.assertNotEqual(ref, self.result(fault))
        self.assertNotEqual(self.result([shot(1, data=b'a'), shot(2, data=b'b')]),
                            self.result([shot(3, data=b'b'), shot(4, data=b'a')]))
        self.assertIn('case /screenshots/screenshot-9.bmp normalized screenshot uptime', self.log.getvalue())

    def test_clipping_neighbors(self):
        def clip(stamp=RTC + 20, before=0, after=0):
            header = b'\x04\x01\0' + b''.join(len(s).to_bytes(4, 'little') + s
                                                for s in [b'UI Oracle', b'CrossPoint Test', b'/Oracle.epub'])
            raw = header + bytes(15) + bytes([before]) + stamp.to_bytes(4, 'little') + bytes([after]) + bytes(128)
            return self.result([(card.CLIP, raw)], 'clippings')

        ref = clip()
        self.assertEqual(ref, clip(RTC + 24))
        for fault in [clip(before=1), clip(after=1), self.result([])]:
            self.assertNotEqual(ref, fault)
        with self.assertRaises(ValueError):
            clip(RTC + 46)
        with self.assertRaises(ValueError):
            self.result([(card.CLIP, b'bad record')], 'clippings')
        with self.assertRaisesRegex(ValueError, 'missing'):
            self.result([], 'clippings')
        for group in ('clipping-journal', 'clipping-detail'):
            self.assertNotEqual(self.result([(card.CLIP, bytes(70))], group),
                                self.result([(card.CLIP, bytes(69) + b'x')], group))

    def test_vocabulary_every_line_and_retained_copy(self):
        def entry(ident='a' * 32, stamp=RTC, word='for'):
            return json.dumps(dict(id=ident, timestamp=stamp, word=word), separators=(',', ':')).encode() + b'\n'

        def vocab(*lines):
            return self.result([(card.VOCAB, b'{"word":"previous"}\n' + b''.join(lines))], 'vocabulary-append')

        ref = vocab(entry(), entry('0' * 32))
        self.assertEqual(ref, vocab(entry('b' * 32, RTC + 4), entry('1' * 32, RTC + 5)))
        for fault in [vocab(entry()), vocab(entry(word='and'), entry()), vocab(entry(), entry(word='and')),
                      vocab(entry(), entry().replace(b',"word"', b', "word"')), self.result([])]:
            self.assertNotEqual(ref, fault)
        for bad in [entry('z' * 32), entry('0' * 31), entry(stamp=RTC - 1), entry(stamp=RTC + 46)]:
            with self.assertRaises(ValueError):
                vocab(bad, entry())
        with self.assertRaisesRegex(ValueError, 'missing'):
            self.result([], 'vocabulary-history')
        run = dict(name='case', group='vocabulary-history', card_files={card.VOCAB: card.digest(entry())})
        with self.assertRaises(ValueError):
            card.compared(self.case, run)
        (self.case / 'vocabulary.jsonl').unlink()
        with self.assertRaises(FileNotFoundError):
            card.compared(self.case, run)
