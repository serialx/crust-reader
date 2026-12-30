"""Negative cases for batch-only proofs."""
from collections import Counter
from pathlib import Path
import unittest
from unittest.mock import patch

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

    def test_differing_parents_and_strict_other_output(self):
        roots = [Path(str(i)) for i in range(4)]
        a, b = ('same', (RTC, '09:00 AM')), ('same', (RTC + 60, '09:01 AM'))
        with patch.object(proof, 'clipping_state', side_effect=[a, b, b, b] * 4):
            self.assertEqual(len(proof.prove('sd-list/x3-cold', roots[:2], roots[2:])[1]), 4)
        for rows in [[a, a, b, b], [a, b, b, ('changed', b[1])]]:
            with patch.object(proof, 'clipping_state', side_effect=rows), self.assertRaises(ValueError):
                proof.prove('sd-list/x3-cold', roots[:2], roots[2:])
