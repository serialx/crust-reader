"""Negative cases for batch-only proofs."""
from collections import Counter
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import unittest
from unittest.mock import mock_open, patch

import batch_proof as proof
from session_clock import RTC


class BatchProofTests(unittest.TestCase):
    def state(self, free, low, charge, fn='caller'):
        return [120000, free, low, 3000], {'screen': Counter([(8, fn, charge)])}

    def test_whole_state_must_have_one_witness(self):
        a, b = self.state(5000, 4000, 24), self.state(4996, 4016, 28)
        self.assertEqual(proof.placement([a, b, b, a], 2)['parent_indexes'], [1, 0])
        for bad in [self.state(4996, 4000, 28), self.state(5000, 4000, 28),
                    self.state(4996, 4016, 28, 'other'), self.state(4996, 4016, 28, '')]:
            with self.assertRaises(ValueError):
                proof.placement([a, b, a, bad], 2)

    def test_spread_and_moving_request(self):
        a = self.state(5000, 4000, 24)
        for b in [a, self.state(4932, 4000, 92), self.state(4996, 4000, 28, 'other'),
                  self.state(4996, 4000, 28, '')]:
            with self.assertRaises(ValueError):
                proof.placement([a, b, a, b], 2)
        with self.assertRaises(ValueError):
            proof.prove('sd-list/x3-cold', [Path('one')] * 2, [Path('two')] * 2)

    def test_minute_only_and_one_second_rollover(self):
        def export(time, tail=b'x'):
            return proof.minute(bytes(109) + time + tail, RTC + 59)[1]
        self.assertEqual(export(b'09:00 AM'), export(b'09:01 AM'))
        self.assertNotEqual(export(b'09:00 AM'), export(b'09:01 AM', b'y'))
        for bad in [b'09:02 AM', b'09:00 PM', b'09:00']:
            with self.assertRaises(ValueError):
                export(bad)

    def test_cache_time_must_match_book_and_recent_list(self):
        entry = bytearray(32)
        entry[:11] = b'ORACLE~1EPU'
        entry[22:26] = (1234).to_bytes(4, 'little')
        entry[28:32] = (1655).to_bytes(4, 'little')
        clip = bytearray(125)
        clip[:3] = b'\x04\x01\x00'
        clip[3:7] = (36).to_bytes(4, 'little')  # First string, then two empty ones.
        clip[67:71] = RTC.to_bytes(4, 'little')
        folder = '/.crosspoint/epub_3902228356_1655_1234/'
        other = '/.crosspoint/epub_3902228356_1655_1235/'

        def check(folders, recent, part='part'):
            files = [(proof.card.CLIP, bytes(clip), None),
                     ('/My Clippings.txt', bytes(109) + b'09:00 AM', None),
                     ('/.crosspoint/recent.json', recent.encode(), None)]
            files.extend((path + 'cover', b'picture', None) for path in folders)
            with patch.object(Path, 'open', mock_open(read_data=bytes(entry))), \
                    patch.object(proof.card, 'files35', return_value=files):
                proof.clipping_files(Path(part), RTC)

        check([folder], folder)
        with self.assertRaisesRegex(ValueError, 'Missing book cache'):
            check([], folder, 'x3-o3-menu')
        for folders in ([other], [folder, other]):
            with self.subTest(folders=folders), self.assertRaisesRegex(ValueError, 'Unexpected book cache'):
                check(folders, folder)
        with self.assertRaisesRegex(ValueError, 'Book cache time missing from recent list'):
            check([folder], '[]')

    def setUp(self):
        self.output = StringIO()
        self.enterContext(redirect_stdout(self.output))

    def clips(self, rows, menu=False):
        case = 'sd-list/x3-sleep-menu' if menu else 'sd-list/x3-cold'
        roots = [Path(str(i)) for i in range(4)]
        with patch.object(proof, 'clipping_state', side_effect=rows):
            return proof.prove(case, roots[:2], roots[2:], shift=-32)[1]

    def clip(self, minute=0, stamp=1, free=5000):
        state = proof.ClipState({}, [], [], 'bmp', 'steps', (), [('a', free, 4000, 20)], [6000])
        return state, (RTC + 60 * minute, f'09:0{minute} AM', 'hash', stamp)

    def test_differing_parents_and_strict_other_output(self):
        a, b = self.clip(), self.clip(1)
        self.assertEqual(len(self.clips([a, b, b, b] * 4)), 4)
        with self.assertRaises(ValueError) as error:
            self.clips([a, a, b, self.clip(free=4968)] * 4)
        self.assertEqual(str(error.exception).count('need two different parent minutes'), 4)
        self.assertEqual(str(error.exception).count('export minute: marks'), 4)
        last = json.loads(self.output.getvalue().splitlines()[-1])
        self.assertEqual(last['raw'], [['a', 4968, 4000, 20]])
        self.assertEqual(last['adjusted'], [['a', 5000, 4032, 20]])
        self.assertEqual(last['peaks'], [6000])

    def test_menu_needs_both_parent_fields(self):
        a, b = self.clip(), self.clip(1, 2)
        self.assertEqual(list(self.clips([a, b, a, b], True)), ['x3-o3-menu'])
        for second, field in [(self.clip(1), 'folder times'), (self.clip(0, 2), 'minutes')]:
            with self.assertRaisesRegex(ValueError, field):
                self.clips([a, second, a, b], True)

    def test_bad_card_does_not_hide_other_refusals(self):
        a = self.clip()
        with self.assertRaises(ValueError) as error:
            self.clips([ValueError('bad card')] + [a] * 15)
        self.assertIn('bad card', str(error.exception))
        self.assertIn('x3-o3-clippings', str(error.exception))
