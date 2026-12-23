"""Host checks for the picture recovery cases: the judge, the fixture and the steps."""
import copy
import struct
import tempfile
import unittest
import zipfile
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageDraw

import fixtures
import picture_recovery as recovery

SCREENS = dict.fromkeys(recovery.SHOTS, 'ClipSelection') | {'page': 'EpubReader'}
CLOSE = 'assert failed: bool HalFile::close() HalStorage.cpp:389 (impl != nullptr)'


def result(kind='png', mode=None):
    """A run with all files, or a good run in which the files of `mode` are missing."""
    log = []
    if mode:
        log = ['[1] [IMG] Failed to open file for reading: ' + ('.px2' if mode == 'cache' else 'img_1_0.px2')]
        if mode == 'file':
            log.append(f'[1] [IMG] Failed to open file for reading: img_1_0.{"jpg" if kind == "jpeg" else kind}')
        log += [f'[1] [DBG] [PNG] Decoding {recovery.FORMATS[kind][1]}: /book/img_1_0',
                '[1] [DBG] [IMG] Cache stream started: readback (350x250, band 16 rows)']
    return dict(shots={name: name for name in recovery.SHOTS}, activities=dict(SCREENS), heap=[],
                refreshes=['[EPD] displayBuffer mode=2 off=0'] * 4, boots=1, log=log)


class RecoveryTests(unittest.TestCase):
    def judge(self, change=None, kind='png', mode='cache'):
        run = result(kind, mode)
        if change:
            change(run)
        return recovery.judge(kind, mode, result(), run)

    def test_a_recovered_picture_passes(self):
        for kind in recovery.FORMATS:
            for mode in recovery.MISSING:
                with self.subTest(kind=kind, mode=mode):
                    self.assertEqual(self.judge(kind=kind, mode=mode), [])

    def test_each_defect_is_rejected(self):
        def crash(run):
            run['log'].append(CLOSE)
            for name in recovery.SHOTS[1:]:
                del run['shots'][name], run['activities'][name]

        changes = {
            'assert failed': crash,
            'Cache write error': lambda run: run['log'].append('[1] [ERR] [IMG] Cache write error at row 46'),
            'select differs': lambda run: run['shots'].update(select='empty frame'),
            '2 boots': lambda run: run.update(boots=2),
            'refreshes differ': lambda run: run['refreshes'].append('[EPD] displayBuffer mode=1 off=0'),
            'was not missing': lambda run: run['log'].pop(0),
            'not decoded again': lambda run: run['log'].pop(1),
            'read back': lambda run: run['log'].pop(),
        }
        for reason, change in changes.items():
            with self.subTest(reason=reason):
                self.assertTrue(any(reason in line for line in self.judge(change)), self.judge(change))

    def test_the_two_modes_are_not_mixed_up(self):
        for mode, other in (('cache', 'file'), ('file', 'cache')):
            bad = recovery.judge('png', mode, result(), result('png', other))
            self.assertEqual(len(bad), 1, bad)
            self.assertIn('the picture file was', bad[0])

    def test_the_reference_must_have_its_files(self):
        recovery.check_plain('png', result())
        with self.assertRaisesRegex(RuntimeError, 'lost its picture files'):
            recovery.check_plain('png', result('png', 'cache'))
        with self.assertRaisesRegex(RuntimeError, 'screens'):
            recovery.check_plain('png', dict(result(), activities={'page': 'EpubReader'}))

    def test_an_unreadable_picture_needs_a_frame_on_each_screen(self):
        run = dict(result(), frames=dict.fromkeys(recovery.SHOTS, True),
                   log=["[1] [ERR] [IMG] Warning: Unsupported feature 'interlaced GIF' in image 'a.gif'."])
        self.assertEqual(recovery.judge_unreadable(run), [])
        for change in (dict(log=run['log'] + [CLOSE]), dict(boots=2), dict(log=[]),
                       dict(frames=dict(run['frames'], lookup=False)), dict(activities={'page': 'EpubReader'})):
            with self.subTest(change=change):
                self.assertEqual(len(recovery.judge_unreadable(copy.deepcopy(run) | change)), 1)

    def test_frames(self):
        console = [{'line': '[1] [DBG] [IMG] Rendering image at 5,7: /book/img_1_0.gif (20x10)'}]
        with tempfile.TemporaryDirectory() as temporary:
            for name, colors in (('frame', dict(outline='black')), ('picture', dict(fill='black')), ('nothing', {})):
                image = Image.new('RGB', (40, 30), 'white')
                ImageDraw.Draw(image).rectangle((5, 7, 24, 16), **colors)
                image.save(Path(temporary) / (name + '.png'))
            self.assertEqual(recovery.frames(Path(temporary), console),
                             {'frame': True, 'picture': False, 'nothing': False})
            with self.assertRaisesRegex(RuntimeError, 'No image'):
                recovery.frames(Path(temporary), [])

    def test_the_gif_book(self):
        for interlaced in (False, True):
            with self.subTest(interlaced=interlaced), tempfile.TemporaryDirectory() as temporary:
                book = Path(temporary) / 'book.epub'
                book.write_bytes((fixtures.TESTS / 'epubs/test_mixed_images.epub').read_bytes())
                fixtures.edit_epub(book, lambda files: recovery.gif_picture(files, interlaced))
                with zipfile.ZipFile(book) as archive:
                    self.assertNotIn(recovery.PICTURE, archive.namelist())
                    self.assertNotIn(b'png_format.png', archive.read('OEBPS/chapter3.xhtml'))
                    self.assertIn(b'images/gif_format.gif" media-type="image/gif"', archive.read('OEBPS/content.opf'))
                    data = archive.read('OEBPS/images/gif_format.gif')
                with Image.open(BytesIO(data)) as image:
                    self.assertEqual((image.format, image.size), ('GIF', (350, 250)))
                # The flags follow the image descriptor: position 0,0 and the size.
                descriptor = struct.pack('<cHHHH', b',', 0, 0, 350, 250)
                self.assertEqual(data[data.index(descriptor) + len(descriptor)] & 0x40, 0x40 * interlaced)

    def test_steps_stop_for_the_debugger_after_the_page(self):
        for kind in (*recovery.FORMATS, recovery.UNREADABLE):
            lines = recovery.steps(kind)
            at = lines.index('mark:painted')
            self.assertEqual([line[5:] for line in lines if line.startswith('shot:')], list(recovery.SHOTS))
            self.assertEqual((lines[at - 1], lines[at + 1]), ('shot:page', 'wait:3'))


if __name__ == '__main__':
    unittest.main()
