"""Fixture selectors must be bounded and staged as part of the recording contract."""
import gzip
import re
import struct
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

from fixtures import (DEEP_FONT, HEAP_TABLES, INDIC_CHAPTER, INDIC_FILE, INDIC_FONT, INDIC_NAMES, INDIC_PAGES, NESTED_CHAPTER,
                      NESTED_FILE, NESTED_FONT, NESTED_PAGE, indic_text, nested_text, prepare, shaping_sections)


def letters(font, style):
    """The code points of one style of a .cpfont. Its data starts with (first, last, first glyph) of each range."""
    count, = struct.unpack_from('<I', font, 32 * (style + 1) + 4)
    start, = struct.unpack_from('<I', font, 32 * (style + 1) + 24)
    ranges = (struct.unpack_from('<II', font, start + 12 * i) for i in range(count))
    return {cp for first, last in ranges for cp in range(first, last + 1)}


def fnv1a(data):
    checksum = 0x811c9dc5
    for byte in data:
        checksum = (checksum ^ byte) * 0x01000193 % 2 ** 32
    return checksum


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

    def test_large_pictures_are_complete_and_larger_than_both_screens(self):
        with tempfile.TemporaryDirectory() as temporary:
            assets = prepare(Path(temporary), 'image-large')
            shapes = {}
            for path, _ in assets:
                data = path.read_bytes()
                size, offset = struct.unpack_from('<I4xI', data, 2)
                width, height, bits = struct.unpack_from('<ii2xH', data, 18)
                self.assertEqual(len(data), size)
                self.assertEqual(size, offset + (width * bits + 31) // 32 * 4 * abs(height))
                self.assertTrue(width > 528 and abs(height) > 800)
                shapes[path.name] = bits, height < 0
            # The viewer opens the first name first.
            self.assertEqual(shapes, {'Image.bmp': (24, False), 'Mono.bmp': (1, True)})

    def test_indic_book_has_indic_names_its_language_and_all_pages(self):
        with tempfile.TemporaryDirectory() as temporary:
            assets = prepare(Path(temporary), 'reader+indic-book')
            books = [(path.name, destination) for path, destination in assets if path.suffix == '.epub']
            self.assertEqual(books, [(INDIC_FILE + '.epub', '/')])
            self.assertTrue(all(path.exists() for path, _ in assets))
            with zipfile.ZipFile(Path(temporary) / 'assets' / books[0][0]) as book:
                self.assertIn('<dc:language>mr</dc:language>', book.read('book.opf').decode())
                self.assertIn(INDIC_CHAPTER, book.read('nav.xhtml').decode())
                chapter = book.read('one.xhtml').decode()
            self.assertEqual(chapter.count('page-break-before'), len(INDIC_PAGES) - 1)
            for page in INDIC_PAGES:
                for paragraph in page:
                    for _, text in paragraph:
                        self.assertIn(text, chapter)

    def test_indic_fonts_are_on_both_sides_of_the_limit_for_shaping_tables(self):
        shaper = (Path(__file__).parents[2] / 'rust/crates/xp-shape/src/host.rs').read_text()
        self.assertEqual(re.findall(r'heap_source: (\d+) \* 1024,', shaper), [str(HEAP_TABLES // 1024)])
        for name, large in [('indic-font', False), ('indic-large-font', True)]:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temporary:
                (folder, destination), = prepare(Path(temporary), 'empty+' + name)
                self.assertEqual(destination, '/.fonts')
                self.assertEqual({path.name for path in folder.iterdir()},
                                 {f'IndicTest_{size}.cpfont' for size in (8, 10, 12, 14)})
                font, = {path.read_bytes() for path in folder.iterdir()}
                self.assertEqual(len(shaping_sections(font)), 4)
                for _, offset, size in shaping_sections(font):
                    self.assertEqual(size > HEAP_TABLES, large)
                    tables = font[offset + 20:offset + 20 + size]
                    self.assertEqual((len(tables), struct.unpack_from('<I', font, offset + 16)[0]), (size, fnv1a(tables)))

    def test_nested_book_and_fonts_belong_together(self):
        for extra, family, source in (('nested-font', 'IndicNested', NESTED_FONT), ('deep-font', 'IndicDeep', DEEP_FONT)):
            with self.subTest(family=family), tempfile.TemporaryDirectory() as temporary:
                assets = prepare(Path(temporary), 'reader+nested-book+' + extra)
                self.assertIn(NESTED_FILE + '.epub', [path.name for path, _ in assets])
                self.assertEqual({path.name for path in assets[-1][0].iterdir()},
                                 {f'{family}_{size}.cpfont' for size in (8, 10, 12, 14)})
                with zipfile.ZipFile(Path(temporary) / 'assets' / (NESTED_FILE + '.epub')) as book:
                    self.assertIn('<dc:language>te</dc:language>', book.read('book.opf').decode())
                    self.assertIn(NESTED_CHAPTER, book.read('nav.xhtml').decode())
                    self.assertTrue(all(text in book.read('one.xhtml').decode() for text in NESTED_PAGE))
                # A failure here means that the text changed: make new fonts with indic_font.py.
                with gzip.open(source) as file:
                    self.assertEqual(set(nested_text()) - set(map(chr, letters(file.read(), 0))), set())

    def test_indic_font_has_the_letters_of_the_book(self):
        # A failure here means that the text changed: make a new font with indic_font.py.
        with gzip.open(INDIC_FONT) as file:
            font = file.read()
        for style, tags in enumerate(['', 'b', 'i', 'b i']):
            with self.subTest(tags=tags):
                # One word is in a script that the font does not have.
                missing = set() if tags else set('বাংলা')
                names = '' if tags else ''.join(INDIC_NAMES)
                self.assertEqual(set(indic_text(tags) + names) - set(map(chr, letters(font, style))), missing)
