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
import settings_pairs as settings


class ExerciseTests(unittest.TestCase):
    def test_source_reach_and_machines(self):
        data = json.loads((select_cases.HERE / 'coverage.json').read_text())
        paired = select_cases.paired_cases
        x4 = [settings.LIBRARY_X4, settings.X4_SLEEP, settings.FALLBACK_X4, settings.PNG_X4]
        cases = set(exercise.CASES) - set(x4)
        self.assertEqual(len(cases), 33)
        self.assertEqual(set(paired(set(), data, 'full', ['x3'])), cases)
        self.assertEqual(set(paired(set(), data, 'core', ['x3'])), cases)
        self.assertEqual(paired(set(), data, 'full', ['x4']), x4)
        self.assertEqual(set(paired(set(), data, 'core', ['x3', 'x4'])), set(exercise.CASES))
        self.assertFalse(paired({'README.md'}, data, 'cases', ['x3']))
        for path, expected in (
            ('rust/crates/xp-ffi/src/app/scene/list/leaves.rs', [*exercise.PICTURES, settings.LIBRARY, settings.LIBRARY_ROW]),
            ('rust/crates/xp-ffi/src/app/epub/children/text.rs',
             [settings.SPACING, settings.TEXT_SLEEP, settings.BOOK_SLEEP, settings.MENU_SLEEP,
              settings.PNG_X3, settings.FALLBACK_X3]),
            ('rust/crates/xp-ffi/src/app/settings/section.rs',
             [*exercise.PICTURES, settings.DICTIONARY, settings.POST, settings.TRANSFER, settings.UPDATE]),
            ('rust/crates/xp-ffi/src/app/settings/section/edits.rs', [*exercise.PICTURES, settings.DICTIONARY]),
            ('rust/crates/xp-ffi/src/settings/table.rs', set(settings.STOPS) - set(settings.SLEEP)),
            ('rust/crates/xp-ffi/src/app/updates/fonts.rs',
             [exercise.OTA, exercise.FONT, exercise.CANCEL, exercise.REPLAY, settings.UPDATE]),
            ('rust/crates/xp-ffi/src/app/updates/manifest.rs',
             [exercise.OTA, exercise.FONT, exercise.CANCEL, exercise.REPLAY]),
            ('rust/crates/xp-ffi/src/plugin/outbox.rs', [exercise.ROTATE, exercise.SHORT]),
            ('rust/crates/xp-ffi/src/web/server/device.rs', [exercise.WEB]),
            ('rust/crates/xp-ffi/src/app/home.rs', [exercise.WEB, *exercise.PICTURES]),
            ('rust/crates/xp-ffi/src/app/settings/painted/recorded.rs', exercise.PICTURES),
            ('lib/GfxRenderer/GfxRenderer.h', exercise.PICTURES),
            ('src/activities/RustAppResources.cpp', [exercise.WEB]),
            ('rust/crates/xp-ffi/src/app/epub/navigation.rs', [exercise.EPUB_KEPT]),
            ('rust/crates/xp-ffi/src/app/epub/xtc/page.rs', [exercise.XTC, exercise.XTC_KEPT]),
            ('rust/crates/xp-ffi/src/app/epub/persistence.rs', [exercise.EPUB_KEPT, exercise.XTC_KEPT]),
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
                         {exercise.OTA, exercise.FONT, exercise.WEB, settings.TRANSFER, settings.POST, settings.UPDATE})

    def test_settings_samples_follow_each_settled_picture(self):
        for case, stops in settings.STOPS.items():
            with self.subTest(case=case), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                assets, steps = exercise.prepare(case, root, 18080)
                self.assertEqual((root / 'wifi.json').exists(), network_heap.is_network(case))
                for name, _, _ in stops:
                    i = steps.index('shot:' + name)
                    self.assertEqual(steps.count('heap:' + name), 1)
                    self.assertEqual(steps[i - 1:i + 2], ['wait-quiet:2', 'shot:' + name, 'heap:' + name])
                if case == settings.POST:
                    self.assertIn('/.dictionaries', [target for _, target in assets])
                    self.assertNotIn('/', [target for _, target in assets])
                if case == settings.SPACING:
                    self.assertEqual(steps[steps.index('heap:popup') + 1:steps.index('shot:selected')],
                                     ['press:down', 'press:confirm', 'wait-quiet:2'])
                    self.assertIn('press:back', steps[steps.index('heap:selected'):steps.index('shot:again')])

    def test_cover_transparent_uses_a_book_without_a_cover(self):
        for case in (settings.FALLBACK_X3, settings.FALLBACK_X4):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                assets, _ = exercise.prepare(case, root, 18080)
                self.assertEqual(json.loads((root / 'settings.json').read_text())['sleepScreen'], 8)
                book = next(path for path, _ in assets if path.name == 'Oracle.epub')
                with zipfile.ZipFile(book) as epub:
                    self.assertNotIn(b'cover', epub.read('book.opf'))

    def test_library_sleep_uses_the_builtin_font(self):
        for case in settings.LIBRARY_SLEEP:
            with self.subTest(case=case), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                assets, steps = exercise.prepare(case, root, 18080)
                self.assertEqual({path.name for path, _ in assets},
                                 {'Oracle.epub', 'sleep-overlay.bmp', 'settings.json', 'state.json'})
                config = json.loads((root / 'settings.json').read_text())
                self.assertNotIn('uiFontFamilyName', config)
                self.assertEqual((config['clockShowInHeader'], config['clockFormat'], config['sleepScreen']), (1, 0, 7))
                self.assertEqual(steps.count('press:down'), int(case == settings.LIBRARY_ROW))
                self.assertLess(steps.index('heap:library'), steps.index('press:power:1600'))
                with patch('presentation_faults.page_kept', return_value=False) as kept:
                    with self.assertRaisesRegex(ValueError, 'Library page'):
                        settings.check(case, root, [], [])
                kept.assert_called_once_with(root / 'run/shots/library.png', root / 'run/shots/sleep.png')

    def test_transparent_sleep_rejects_a_missing_page(self):
        with tempfile.TemporaryDirectory() as folder, patch('presentation_faults.page_kept', return_value=False):
            with self.assertRaisesRegex(ValueError, 'behind the sleep picture'):
                settings.check(settings.TEXT_SLEEP, Path(folder), [], [])
            with self.assertRaisesRegex(ValueError, 'Sleep picture refused'):
                settings.check(settings.BOOK_SLEEP, Path(folder), [], [{'line': 'left out: page unavailable'}])

    def test_png_requires_the_board_cache_and_preserves_all_files(self):
        for case in settings.PNG_SLEEP:
            _, size, digest, sleep = settings.PNG_SLEEP[case]
            card = {settings.CACHE: digest, '/Oracle.epub': 'book'}
            with self.subTest(case=case), patch('stored_card.record', return_value=card), \
                    patch('stored_card.files35', return_value=[(settings.CACHE, bytes(size), None)]):
                shots = [('sleep', sleep, 'Sleep')]
                self.assertEqual(settings.check(case, None, shots, [])['files'], card)
                with self.assertRaisesRegex(ValueError, 'picture'):
                    settings.check(case, None, [('sleep', 'wrong', 'Sleep')], [])
                with patch('stored_card.files35', return_value=[(settings.CACHE, bytes(size - 1), None)]):
                    with self.assertRaisesRegex(ValueError, 'length'):
                        settings.check(case, None, shots, [])
                card['/.crosspoint/sleep_1.ovl'] = digest
                with self.assertRaisesRegex(ValueError, 'cache'):
                    settings.check(case, None, shots, [])
                del card['/.crosspoint/sleep_1.ovl']
                del card[settings.CACHE]
                with self.assertRaisesRegex(ValueError, 'cache'):
                    settings.check(case, None, shots, [])
                card[settings.CACHE] = 'wrong'
                with self.assertRaisesRegex(ValueError, 'cache'):
                    settings.check(case, None, shots, [])

    def test_dictionary_needs_the_intermediate_write_and_clear(self):
        shots = [('dictionary', 'none', 'Settings'), ('chosen', 'name', 'Settings'), ('cleared', 'none', 'Settings')]
        with tempfile.TemporaryDirectory() as folder, patch('settings_pairs.settings', return_value=b'{}') as saved, \
                patch('stored_card.record', return_value={}):
            root = Path(folder)
            chosen = root / 'chosen.json'
            chosen.write_text('{}')
            with self.assertRaisesRegex(ValueError, 'Oracle'):
                settings.check(settings.DICTIONARY, root, shots, [])
            chosen.write_text('{"dictionaryName":"Oracle"}')
            result = settings.check(settings.DICTIONARY, root, shots, [])
            self.assertEqual(result['chosen'], exercise.capture.sha(chosen))
            saved.return_value = chosen.read_bytes()
            with self.assertRaisesRegex(ValueError, 'cleared'):
                settings.check(settings.DICTIONARY, root, shots, [])

    def test_dictionary_post_needs_the_field_on_the_card(self):
        with tempfile.TemporaryDirectory() as folder, patch('settings_pairs.http.client.HTTPConnection') as client:
            root = Path(folder)
            response = client.return_value.getresponse.return_value
            response.status = 200
            response.read.return_value = b'Applied 1 setting(s)'
            settings.post_dictionary(root, 18080)
            client.return_value.request.assert_called_once_with(
                'POST', '/api/settings', '{"dictionaryName":1}', {'Content-Type': 'application/json'})
            with patch('stored_card.files35', return_value=[(settings.SETTINGS, b'{}', {})]):
                with self.assertRaisesRegex(ValueError, 'POST did not save'):
                    settings.check(settings.POST, root, [], [])
            response.read.return_value = b'Applied 0 setting(s)'
            with self.assertRaisesRegex(ValueError, 'Dictionary POST'):
                settings.post_dictionary(root, 18080)

    def test_transfer_needs_sd_font_after_restart(self):
        shots = [('home', 'initial', 'Home'), ('exit', 'initial', 'Home')]
        font = dict(line='Found family: NotoSans (3 files)')
        logs = [font, dict(line='Silent restart (target=home)')]
        with patch('settings_pairs.settings', return_value=b'{"uiFontFamilyName":"NotoSans"}'), \
                patch('stored_card.record', return_value={}):
            with self.assertRaisesRegex(ValueError, 'unavailable'):
                settings.check(settings.TRANSFER, None, shots, logs)
            settings.check(settings.TRANSFER, None, shots, [*logs, font])

    def test_active_font_update_installs_the_missing_size(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            exercise.prepare(settings.UPDATE, root, 18080)
            replies = settings.update_files(root, 18080)
            family, = json.loads(replies['/fonts.json'])['families']
            file, = family['files']
            body = replies['/' + file['name']]
            self.assertEqual(family['name'], json.loads((root / 'settings.json').read_text())['uiFontFamilyName'])
            self.assertEqual((file['size'], file['crc32']), (len(body), zlib.crc32(body)))
            self.assertFalse((root / 'assets' / family['name'] / file['name']).exists())
            card = [(settings.SETTINGS, (root / 'settings.json').read_bytes(), {})]
            with patch('stored_card.files35', return_value=card):
                with self.assertRaisesRegex(ValueError, 'installed font'):
                    settings.check(settings.UPDATE, root, [], [])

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
