"""Host checks for the presentation fault cases: the judge, the patches and the steps."""
import copy
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from PIL import Image, ImageOps

import presentation_faults as faults

BORDER = ['[EPD] displayBuffer mode=2 off=0', '[EPD] displayBuffer mode=1 off=0']
PAGE = ['[EPD] displayBuffer mode=1 off=0', '[EPD] displayGrayBuffer']


def result(case, mode):
    """A good run."""
    run = dict(shots={'before': 'list', 'end': 'book', faults.PAGE: 'page'},
               activities={'before': 'EpubReader', 'end': 'EpubReader'}, heap=[], refreshes=list(PAGE), boots=1,
               crash=[], moved=mode == 'moved', wire_sha256='bytes')
    if mode in ('unread', 'refused'):
        run['wire_sha256'] = 'white under the popup'
    if case.startswith('screenshot'):
        run.update(files=['file'], refreshes=PAGE + (BORDER if mode == 'plain' else []))
        kept = 'page' if case == 'screenshot' else 'list'
        run['shots']['end'] = 'black and white page' if mode == 'plain' else kept
    if case == 'second-sleep':
        run.update(kept=True)
        run['activities']['end'] = 'Sleep'
    return run


class JudgeTests(unittest.TestCase):
    def judge(self, case, mode, change=None):
        run = copy.deepcopy(result(case, mode))
        if change:
            change(run)
        return faults.judge(case, result(case, 'plain'), run)

    def test_good_runs_pass(self):
        for case, mode in (('moved-book', 'moved'), ('folder-read', 'unread'), ('options-copy', 'refused'),
                           ('screenshot', 'refused'), ('screenshot-gray', 'refused'), ('second-sleep', 'plain')):
            with self.subTest(case=case):
                self.assertEqual(self.judge(case, mode), [])

    def test_each_defect_is_rejected(self):
        changes = {
            ('moved-book', 'moved'): {
                'moved the finished book': lambda run: run.update(moved=False),
                'the panel bytes differ': lambda run: run.update(wire_sha256='white under the popup'),
                'the refreshes differ': lambda run: run['refreshes'].pop(),
                'the last picture differs': lambda run: run['shots'].update(end='other'),
                'screens differ before': lambda run: run['shots'].update(before='other'),
                'expected {': lambda run: run['activities'].update(end='Home'),
            },
            ('folder-read', 'unread'): {
                'the panel bytes are those': lambda run: run.update(wire_sha256='bytes'),
                'the refreshes differ': lambda run: run['refreshes'].pop(),
                'the pictures differ': lambda run: run['shots'].update(end='other'),
                'expected {': lambda run: run['activities'].update(end='Home'),
            },
            ('options-copy', 'refused'): {
                'the panel bytes are those': lambda run: run.update(wire_sha256='bytes'),
                'the refreshes differ': lambda run: run['refreshes'].pop(),
                'the pictures differ': lambda run: run['shots'].update(end='other'),
            },
            ('screenshot', 'refused'): {
                'screenshot files []': lambda run: run.update(files=[]),
                "screenshot files ['short']": lambda run: run.update(files=['short']),
                'refreshes [': lambda run: run['refreshes'].extend(BORDER),
                'is not the page': lambda run: run['shots'].update(end='border'),
            },
            ('screenshot-list', 'refused'): {
                'refreshes [': lambda run: run['refreshes'].extend(BORDER),
                'is not the page': lambda run: run['shots'].update(end='page'),
            },
            ('second-sleep', 'plain'): {
                'lost the page': lambda run: run.update(kept=False),
                'expected the popup and the picture': lambda run: run['refreshes'].pop(),
                'the last screen is EpubReader': lambda run: run['activities'].update(end='EpubReader'),
            },
        }
        for (case, mode), rows in changes.items():
            common = {'2 boots': lambda run: run.update(boots=2),
                      'assert failed': lambda run: run['crash'].append('assert failed: free'),
                      'no last picture': lambda run: run['shots'].pop('end')}
            for reason, change in (rows | common).items():
                with self.subTest(case=case, reason=reason):
                    self.assertTrue(any(reason in line for line in self.judge(case, mode, change)))

    def test_a_seeded_run_needs_its_own_reason(self):
        def main(crash):
            def run(args, identity, case, machine, mode):
                made = result(case, mode)
                if mode == 'seeded':
                    made.update(kept=False)
                    if crash:
                        made = dict(result(case, 'plain'), crash=['abort'])
                return made
            with tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                (root / 'identity.json').write_text(json.dumps(
                    {key + part: 'x' for key in ('cli', 'qemu', 'wire_plugin') for part in ('', '_sha256')}))
                argv = ['x', '--build', folder, '--emulator-identity', str(root / 'identity.json'),
                        '--out', str(root / 'out'), '--cases', 'second-sleep']
                with mock.patch('sys.argv', argv), mock.patch.object(faults, 'run', run), \
                        mock.patch.object(faults.capture, 'sha', lambda _: 'x'), mock.patch('builtins.print') as shown:
                    return faults.main(), [call.args[2] for call in shown.call_args_list]
        self.assertEqual(main(crash=False), (0, ['x3', 'x3']))
        self.assertEqual(main(crash=True)[0], 1)


class PatchTests(unittest.TestCase):
    def test_only_one_function_or_instruction_can_match(self):
        table = {'A::f(int)': (16, 4), 'A::f(int) [clone]': (32, 4), 'xp_one': (48, 4)}
        self.assertEqual(faults.find(table, 'xp_one'), 48)
        for name in ('A::f(', 'missing'):
            with self.subTest(name=name), self.assertRaises(RuntimeError):
                faults.find(table, name)
        rows = [(0, 4, 'jal 10 <A::f(int)>'), (4, 2, 'jal 10 <B::g()>'), (8, 4, 'j 10 <C>'), (12, 4, 'j 10 <C>')]
        self.assertEqual(faults.only(rows, r'^jal.*A::f', 'test'), 0)
        for pattern in ('B::g', '<C>', 'none'):  # Too short, twice, never.
            with self.subTest(pattern=pattern), self.assertRaises(RuntimeError):
                faults.only(rows, pattern, 'test')

    def test_near_and_far_calls_of_the_frame_are_found(self):
        name = '<xp_native_screen_replace_pending>'
        for rows in ([(8, 4, f'jal 420aff42 {name}')],
                     [(4, 4, 'auipc ra,0xffde0'), (8, 4, f'jalr 1606(ra) # 420aff42 {name}')]):
            self.assertEqual(faults.only(rows, faults.INSTALL_CALL, 'test'), 8)

    def test_runs_without_a_fault_have_no_patch(self):
        for case, mode in (('moved-book', 'plain'), ('moved-book', 'moved'), ('second-sleep', 'plain'),
                           ('folder-read', 'plain'), ('folder-read', 'seeded'), ('options-copy', 'seeded')):
            self.assertEqual(faults.patches(None, case, mode), {})


class PictureTests(unittest.TestCase):
    def test_chapter_requires_a_matching_reader_bmp(self):
        with tempfile.TemporaryDirectory() as folder:
            case = Path(folder) / 'chapter'
            (case / 'run').mkdir(parents=True)
            (case / 'run/console.jsonl').write_text('')
            page = Image.new('1', (32, 8), 1)
            page.save(case.parent / 'before.png')
            bmp = case / 'Oracle_ch1_p0.bmp'
            screens = [dict(image='before.png'), {}]
            with self.assertRaisesRegex(ValueError, 'one chapter screenshot'):
                faults.capture.check_chapter(case, 'cli', 0, False, screens)
            with mock.patch.object(faults.capture, 'saved', return_value=['digest']):
                page.save(bmp)
                faults.capture.check_chapter(case, 'cli', 0, False, screens)
                self.assertEqual(screens[-1]['screenshot_sha256'], 'digest')
                page.putpixel((3, 2), 0)
                page.save(bmp)
                with self.assertRaisesRegex(ValueError, 'differs'):
                    faults.capture.check_chapter(case, 'cli', 0, False, screens)

    def test_overlay_reads_the_saved_screenshot(self):
        self.assertIs(faults.saved, faults.capture.saved)
        with tempfile.TemporaryDirectory() as folder:
            case = Path(folder) / 'overlay'
            (case / 'run').mkdir(parents=True)
            path = '/screenshots/screenshot-1.bmp'
            (case / 'run/console.jsonl').write_text(json.dumps(dict(line=f'Screenshot saved to {path}')))
            image = Image.new('1', (32, 8), 1)
            image.putpixel((3, 2), 0)
            image.save(case.parent / 'before.png')
            bmp = case / 'screenshot-1.bmp'
            image.save(bmp)
            screens = [dict(id='dialog', image='before.png'),
                       dict(id='overlay-saved', refresh_requests=['fast', 'half'], panel_refreshes=4)]
            with mock.patch.object(faults.capture.subprocess, 'run') as run:
                faults.capture.check_overlay(case, 'cli', 0, False, screens)
            run.assert_called_once_with(['cli', 'sd', 'get', case / 'run/card.img', path, bmp],
                                        check=True, stdout=faults.capture.subprocess.DEVNULL)
            self.assertEqual(screens[1]['screenshot_sha256'], faults.capture.sha(bmp))

    def kept(self, change):
        with tempfile.TemporaryDirectory() as folder:
            before, after = Path(folder) / 'a.png', Path(folder) / 'b.png'
            page = Image.new('L', (480, 800), 240)
            page.paste(16, (20, 20, 400, 60))
            page.save(before)
            slept = page.copy()
            slept.paste(0, (200, 350, 260, 420))
            change(slept).save(after)
            return faults.page_kept(before, after)

    def test_the_page_must_stay_outside_the_picture(self):
        self.assertTrue(self.kept(lambda image: image))
        self.assertTrue(self.kept(ImageOps.invert))
        self.assertFalse(self.kept(lambda image: Image.new('L', image.size, 240)))

    def test_the_picture_must_be_there(self):
        def without(image):
            image.paste(240, (200, 350, 260, 420))
            return image
        self.assertFalse(self.kept(without))


class StepTests(unittest.TestCase):
    def test_the_debugger_has_time_before_the_trigger(self):
        suite = json.loads((faults.HERE / 'screens.json').read_text())
        for case in faults.CASES:
            with self.subTest(case=case):
                lines = faults.steps(case, faults.screens_of(case, suite), 'x3')
                mark = lines.index('mark:ready')
                self.assertEqual(lines[mark - 1:mark + 2], ['shot:before', 'mark:ready', 'wait:3'])
                self.assertTrue(lines[mark + 2].startswith(('press:', 'hmp:')))
                self.assertFalse(any(line.startswith('press:') for line in lines[mark + 3:]))
        # Down is held while Power is, and Power is released last. Another order turns the page.
        self.assertEqual([line.split()[-2:] for line in faults.CHORD if line.startswith('hmp:')],
                         [['power', 'true'], ['down', 'true'], ['down', 'false'], ['power', 'false']])
        self.assertIn('shot:' + faults.PAGE, faults.steps('screenshot', faults.screens_of('screenshot', suite), 'x3'))


if __name__ == '__main__':
    unittest.main()
