import unittest
from PIL import Image

from serial_screenshot import compare


class SerialScreenshotTests(unittest.TestCase):
    def test_controller_rows_against_portrait_panel(self):
        rows = ['SCREENSHOT_BEGIN:2:8:2', 'S:00000000:8001', 'SCREENSHOT_END']
        panel = Image.new('L', (2, 8))
        panel.putpixel((1, 0), 255)
        panel.putpixel((0, 7), 255)
        self.assertEqual(compare(rows, panel), 2)
        self.assertEqual(compare(rows, panel.point(lambda x: 255 - x), dark=True), 2)
        panel.putpixel((0, 0), 255)
        with self.assertRaisesRegex(ValueError, 'differs'):
            compare(rows, panel)
        with self.assertRaisesRegex(ValueError, 'source unavailable'):
            compare(['SCREENSHOT_ERROR:source unavailable'], panel)
        with self.assertRaisesRegex(ValueError, 'No complete'):
            compare(rows[:-1], panel)
