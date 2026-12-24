"""Fixture selectors must be bounded and staged as part of the recording contract."""
import subprocess
import tempfile
import unittest
from pathlib import Path

from fixtures import prepare


class FixtureEntryTests(unittest.TestCase):
    def test_selector_validation_and_frontlight_state(self):
        with tempfile.TemporaryDirectory() as temporary:
            binary = Path(temporary) / 'fixture-test'
            source = Path(__file__).parent / 'firmware/FixtureTest.cpp'
            subprocess.run(['c++', '-std=c++17', '-Wall', '-Wextra', '-Werror',
                            '-I', str(source.parents[3] / 'rust/crates/xp-ffi/include'), str(source),
                            '-o', str(binary)], check=True, capture_output=True)
            subprocess.run([str(binary)], check=True, capture_output=True)

    def test_entry_assets_and_rejected_inputs(self):
        for name, expected in [('details-plain', b'details-plain'), ('details-cover', b'details-cover'),
                               ('settings-home-button', b'settings-home-button'), ('unknown', b'unknown'), ('oversized', b'x' * 32)]:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temporary:
                assets = prepare(Path(temporary), 'entry-' + name)
                self.assertEqual(assets[0][0].read_bytes(), expected)
                self.assertEqual(assets[0][1], '/.crosspoint')
                if name == 'details-cover':
                    self.assertEqual(assets[1][0].name, 'OracleCover.png')
                    self.assertEqual(assets[1][0].read_bytes()[:8], b'\x89PNG\r\n\x1a\n')
                    self.assertEqual(assets[1][1], '/')
                else:
                    self.assertEqual(len(assets), 1)

    def test_undeclared_fixture_is_not_silently_staged(self):
        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaisesRegex(ValueError, 'Unknown activity fixture'):
                prepare(Path(temporary), 'entry-typo')

    def test_blocked_file_has_a_filled_folder_in_place_of_its_temporary_file(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder, destination = prepare(Path(temporary), 'empty+blocked:opds.json')[-1]
            self.assertEqual((folder.name, destination), ('opds.json.tmp', '/.crosspoint'))
            self.assertTrue(any(folder.iterdir()))

    def test_wifi_forget_uses_a_public_saved_credential(self):
        with tempfile.TemporaryDirectory() as temporary:
            assets = prepare(Path(temporary), 'entry-wifi-forget')
            self.assertEqual(assets[0][0].read_bytes(), b'wifi-forget')
            self.assertEqual(assets[1][0].name, 'wifi.json')
            self.assertEqual(assets[1][0].read_text(),
                             '{"credentials":[{"ssid":"1","password":"fixture-password"}]}\n')
            self.assertTrue(all(destination == '/.crosspoint' for _, destination in assets))
