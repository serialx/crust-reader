"""Check the X3 pair inputs, refusal paths and selection without starting QEMU."""
import json
from pathlib import Path
import tempfile
import unittest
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
            ('rust/crates/xp-ffi/src/app/home.rs', [exercise.WEB]),
            ('src/activities/RustAppResources.cpp', [exercise.WEB]),
        ):
            self.assertEqual(paired({path}, data, 'cases', ['x3']), sorted(expected))
        with self.assertRaisesRegex(ValueError, 'Unknown paired'):
            paired(set(), {'paired': [{'cases': ['missing']}]}, 'full', ['x3'])
        self.assertTrue(all(select_cases.runner(case) == 'guard_pair.py' for case in cases))
        self.assertEqual({case for case in cases if network_heap.is_network(case)},
                         {exercise.OTA, exercise.FONT, exercise.WEB})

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
