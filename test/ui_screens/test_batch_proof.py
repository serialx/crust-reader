"""Negative cases for batch-only proofs."""
from collections import Counter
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

        def check(folders, recent):
            files = [(proof.card.CLIP, bytes(clip), None),
                     ('/My Clippings.txt', bytes(109) + b'09:00 AM', None),
                     ('/.crosspoint/recent.json', recent.encode(), None)]
            files.extend((path + 'cover', b'picture', None) for path in folders)
            with patch.object(Path, 'open', mock_open(read_data=bytes(entry))), \
                    patch.object(proof.card, 'files35', return_value=files):
                proof.clipping_files(Path('part'), RTC)

        check([folder], folder)
        for folders in ([other], [folder, other]):
            with self.subTest(folders=folders), self.assertRaisesRegex(ValueError, 'Unexpected book cache'):
                check(folders, folder)
        with self.assertRaisesRegex(ValueError, 'Book cache time missing from recent list'):
            check([folder], '[]')

    def test_differing_parents_and_strict_other_output(self):
        roots = [Path(str(i)) for i in range(4)]
        a, b = ('same', (RTC, '09:00 AM')), ('same', (RTC + 60, '09:01 AM'))
        with patch.object(proof, 'clipping_state', side_effect=[a, b, b, b] * 4):
            self.assertEqual(len(proof.prove('sd-list/x3-cold', roots[:2], roots[2:])[1]), 4)
        for rows in [[a, a, b, b], [a, b, b, ('changed', b[1])]]:
            with patch.object(proof, 'clipping_state', side_effect=rows), self.assertRaises(ValueError):
                proof.prove('sd-list/x3-cold', roots[:2], roots[2:])
