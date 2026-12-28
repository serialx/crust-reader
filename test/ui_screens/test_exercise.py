"""Check the X3 pair inputs, refusal paths and selection without starting QEMU."""
import json
from pathlib import Path
import struct
import tempfile
import unittest
import zipfile
import zlib
from unittest.mock import patch

import exercise
import network_heap
import select_cases


class ExerciseTests(unittest.TestCase):
    def test_source_reach_and_machines(self):
        data = json.loads((select_cases.HERE / 'coverage.json').read_text())
        paired = select_cases.paired_cases
        cases = set(exercise.CASES)
        self.assertEqual(set(paired(set(), data, 'full', ['x3'])), cases)
        self.assertEqual(set(paired(set(), data, 'core', ['x3'])), cases)
        self.assertFalse(paired(set(), data, 'full', ['x4']))
        self.assertFalse(paired({'README.md'}, data, 'cases', ['x3']))
        for path, expected in (
            ('rust/crates/xp-ffi/src/app/updates/manifest.rs',
             [exercise.OTA, exercise.FONT, exercise.CANCEL, exercise.REPLAY]),
            ('rust/crates/xp-ffi/src/plugin/outbox.rs', [exercise.ROTATE, exercise.SHORT]),
            ('rust/crates/xp-ffi/src/web/server/device.rs', [exercise.WEB]),
            ('rust/crates/xp-ffi/src/app/home.rs', [exercise.WEB, *exercise.PICTURES]),
            ('rust/crates/xp-ffi/src/app/settings/painted/recorded.rs', exercise.PICTURES),
            ('lib/GfxRenderer/GfxRenderer.h', exercise.PICTURES),
            ('src/activities/RustAppResources.cpp', [exercise.WEB]),
            ('rust/crates/xp-ui/src/boot/mod.rs', [exercise.XTC]),
            ('rust/crates/xp-ffi/src/xtc_owner/resident.rs', [exercise.XTC]),
            ('rust/crates/xp-core/src/png/mod.rs', [exercise.PNG]),
            ('rust/crates/xp-ffi/src/app/home_books.rs', [exercise.PNG, exercise.WEB]),
        ):
            self.assertEqual(paired({path}, data, 'cases', ['x3']), sorted(expected))
        with self.assertRaisesRegex(ValueError, 'Unknown paired'):
            paired(set(), {'paired': [{'cases': ['missing']}]}, 'full', ['x3'])
        self.assertTrue(all(select_cases.runner(case) == 'guard_pair.py' for case in cases))
        self.assertEqual({case for case in cases if network_heap.is_network(case)},
                         {exercise.OTA, exercise.FONT, exercise.WEB})

    def test_picture_stops_capture_once_after_navigation(self):
        from presentation_faults import CHORD
        with tempfile.TemporaryDirectory() as folder:
            for name in exercise.PICTURES:
                root = Path(folder)
                _, steps = exercise.prepare(name, root, 18080)
                start = steps.index(CHORD[0])
                self.assertEqual(steps.count(CHORD[0]), 1)
                self.assertEqual(steps[start:start + len(CHORD)], CHORD)
                self.assertLess(steps.index('heap:before'), start)
                self.assertLess(start, steps.index('shot:restored'))
                self.assertFalse(any(step.startswith('press:') for step in steps[start:]))
                if name.endswith('back-home'):
                    self.assertEqual(steps.count('press:back'), 3)

    def test_source_file_and_feedback_are_independent_checks(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            case = 'exercise/x3-picture-root'
            shots = [('before', 'A', 'SettingsList'), ('restored', 'A', 'SettingsList')]
            probe = root / 'gdb.log'
            probe.write_text('')
            with self.assertRaisesRegex(ValueError, 'Missing or ambiguous'):
                exercise.check_picture(root, case, None, shots, [])
            probe.write_text('displayed-source=0\n')
            with self.assertRaisesRegex(ValueError, 'no displayed source'):
                exercise.check_picture(root, case, None, shots, [])
            self.assertEqual(json.loads((root / 'source.json').read_text()), {'displayed_source': False})
            probe.write_text('displayed-source=1\n')
            with self.assertRaisesRegex(ValueError, 'found 0'):
                exercise.check_picture(root, case, None, shots, [])
            with patch('capture.check_picture', return_value='bmp'):
                self.assertEqual(exercise.check_picture(root, case, None, shots, []),
                                 dict(displayed_source=True, screenshot_sha256='bmp'))
                shots[1] = ('restored', 'B', 'SettingsList')
                with self.assertRaisesRegex(ValueError, 'after screenshot feedback'):
                    exercise.check_picture(root, case, None, shots, [])

    def test_xtc_matches_panel_and_turns(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            assets, _ = exercise.prepare(exercise.XTC, root, 18080)
            book, = [path for path, dest in assets if dest == '/']
            data = book.read_bytes()
            page, = struct.unpack_from('<Q', data, 32)  # data_offset in test/xtc_diff/generate.py
            self.assertEqual(struct.unpack_from('<4sHH', data, page), (b'XTH\0', 528, 792))
            shots = [('first', 'same', 'XtcReader'), ('next', 'same', 'XtcReader')]
            with self.assertRaisesRegex(ValueError, 'different grayscale pages'):
                exercise.check(exercise.XTC, root, None, shots, [])

    def test_png_cover_requires_successful_conversion(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            exercise.prepare(exercise.PNG, root, 18080)
            with zipfile.ZipFile(root / 'Oracle.epub') as book:
                self.assertIn(b'href="test.png" media-type="image/png"', book.read('book.opf'))
                self.assertEqual(book.read('test.png'), (root / 'cover.png').read_bytes())
            logs = [{'line': 'Generated thumb BMP from PNG cover image, success: no'}]
            with self.assertRaisesRegex(ValueError, 'PNG cover conversion'):
                exercise.check(exercise.PNG, root, None, [('cover', 'pixels', 'Home')], logs)

    def test_refusal_data(self):
        replies = exercise.replies(exercise.FONT, 18080)
        manifest = json.loads(replies['/fonts.json'])
        self.assertEqual(manifest['baseUrl'], 'http://10.0.2.2:18080/')
        file, = manifest['families'][0]['files']
        body = replies['/' + file['name']]
        self.assertEqual(len(body), file['size'])
        self.assertNotEqual(zlib.crc32(body), file['crc32'])
        self.assertEqual(json.loads(exercise.replies(exercise.OTA, 18080)['/latest'])['assets'], [])

    def test_no_install_and_no_false_replay(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            _, steps = exercise.prepare(exercise.CANCEL, root, 18080)
            self.assertIn('press:back', steps[steps.index('shot:prompt'):])
            self.assertNotIn('press:confirm', steps[steps.index('shot:prompt'):])
            shots = [('error', 'same', 'SdFirmwareUpdate'), ('replay', 'same', 'SdFirmwareUpdate')]
            with self.assertRaisesRegex(ValueError, 'saved screenshot'):
                exercise.check(exercise.REPLAY, root, None, shots, [])
            with self.assertRaisesRegex(ValueError, 'Wrong activity'):
                exercise.check(exercise.CANCEL, root, None, shots, [])

    def test_queue_must_rotate_or_preserve_previous(self):
        with tempfile.TemporaryDirectory() as folder, patch('exercise.subprocess.run'):
            root = Path(folder)
            shots = [('first', 'pixels', 'XtcReader')]
            (root / 'events.jsonl').write_bytes(exercise.PREVIOUS)
            exercise.check(exercise.SHORT, root, None, shots, [])
            with self.assertRaisesRegex(ValueError, 'after rotation'):
                exercise.check(exercise.ROTATE, root, None, shots, [])
            (root / 'events.jsonl').write_bytes(b'')
            with self.assertRaisesRegex(ValueError, 'previous event'):
                exercise.check(exercise.SHORT, root, None, shots, [])
