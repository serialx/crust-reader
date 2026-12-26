"""Host checks for the dictionary screenshot cases: the judge, the patches and the picture comparison."""
import copy
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from PIL import Image

import screenshot_rows as rows

GOOD = dict(shots={'before': 'page', 'end': 'page'}, crash=[], boots=1, files=['file'], equal=[True], failed=False,
            activities={'before': 'DictionaryDefinition', 'end': 'DictionaryDefinition'}, refreshes=['FAST', 'HALF'])
NONE = dict(GOOD, files=[], equal=[], failed=True, refreshes=[])


class ScreenshotRowsTests(unittest.TestCase):
    def test_good_runs_pass(self):
        for mode, run in (('plain', GOOD), ('tight', GOOD), ('refused', NONE)):
            self.assertEqual(rows.judge('definition', mode, run), [])

    def test_each_defect_is_rejected(self):
        for reason, change in {
                '0 files': NONE, 'the file differs': {'equal': [False]}, 'screen differs': {'shots': {'before': 1, 'end': 2}},
                '2 boots': {'boots': 2}, 'assert': {'crash': ['assert failed']}, 'refreshes': {'refreshes': ['FAST']},
                'no last picture': {'shots': {'before': 'page'}},
                'screens {': {'activities': {'before': 'DictionaryDefinition', 'end': 'Home'}}}.items():
            with self.subTest(reason=reason):
                bad = rows.judge('definition', 'tight', dict(copy.deepcopy(GOOD), **change))
                self.assertTrue(any(reason in line for line in bad), bad)
        # A refused allocation must stay visible.
        self.assertIn('not in the log', ' '.join(rows.judge('definition', 'refused', dict(NONE, failed=False))))
        self.assertIn('1 files', ' '.join(rows.judge('definition', 'refused', GOOD)))

    def test_patches_name_the_failing_allocations(self):
        listing = [(at, 4, 'jal 42 <... > makeUniqueNoThrow<unsigned char []>(unsigned int)>') for at in (10, 20, 30)]
        table = {'screenshot::File::prepare(screenshot::Source const&)': (8, 40)}
        with mock.patch.object(rows.recovery, 'functions', return_value=table), \
                mock.patch.object(rows.faults, 'listing', return_value=listing) as listed:
            self.assertEqual([list(rows.patches('elf', mode)) for mode in ('plain', 'tight', 'refused')], [[], [20], [20, 30]])
            listed.return_value = listing[1:]
            self.assertRaises(RuntimeError, rows.patches, 'elf', 'tight')

    def test_picture_comparison(self):
        with tempfile.TemporaryDirectory() as folder:
            bmp, png = Path(folder) / 'a.bmp', Path(folder) / 'a.png'
            image = Image.new('1', (32, 8), 1)
            image.putpixel((3, 2), 0)
            image.save(bmp)
            # Clockwise landscape: the left side of the file is at the bottom of the panel.
            shown = Image.new('L', (8, 32), 255)
            shown.putpixel((2, 28), 0)
            shown.save(png)
            self.assertTrue(rows.same_picture(bmp, png, 1))
            self.assertFalse(rows.same_picture(bmp, png, 3))
            self.assertFalse(rows.same_picture(bmp, png, 1, inverted=True))
            shown.point(lambda v: 255 - v).save(png)
            self.assertTrue(rows.same_picture(bmp, png, 1, inverted=True))
            shown.putpixel((5, 5), 0)
            shown.save(png)
            self.assertFalse(rows.same_picture(bmp, png, 1))


if __name__ == '__main__':
    unittest.main()
