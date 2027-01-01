import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image

import display_proof as proof


class DisplayTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        case = self.root / 'x3-o0-d0-page'
        self.run = case / 'run'
        self.run.mkdir(parents=True)
        bmp = case / 'saved.bmp'
        Image.new('1', (3, 2)).save(bmp)
        result = dict(case=case.name, checks=dict(bmp=proof.capture.sha(bmp), restored=False))
        (self.root / 'result.json').write_text(json.dumps(result))
        frames = [dict(step='shot', name=n, file=n+'.png') for n in ('page', 'restored')]
        (self.run / 'run.jsonl').write_text('\n'.join(map(json.dumps, frames)))
        Image.new('L', (3, 2)).save(self.run / 'page.png')

    def paint(self, x, gray):
        frame = Image.new('L', (3, 2))
        frame.putpixel((x, 0), gray)
        frame.save(self.run / 'restored.png')
        return proof.inspect(self.root)

    def test_gray_location_is_reported_separately(self):
        a, b = self.paint(0, 64), self.paint(1, 64)
        self.assertTrue(a['one_bit'])
        self.assertEqual(a['false_checks'], ['restored'])
        self.assertEqual((a['gray_pixels'], b['gray_pixels']), (1, 1))
        self.assertNotEqual(a['restored'], b['restored'])
        with self.assertRaisesRegex(ValueError, 'one-bit'):
            self.paint(0, 255)

    def test_missing_picture(self):
        with self.assertRaises(FileNotFoundError):
            proof.inspect(self.root)
