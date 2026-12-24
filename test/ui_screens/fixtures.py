"""Small public, synthetic fixtures generated outside the source tree."""
import gzip
import importlib.util
import html
import shutil
import struct
import tarfile
import zipfile
import zlib
from pathlib import Path

TESTS = Path(__file__).resolve().parents[1]


def epub(path, title="UI Oracle", chapter="First chapter", *, cover=None):
    files = {
        'mimetype': 'application/epub+zip',
        'META-INF/container.xml': '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
        'book.opf': '''<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">ui-oracle</dc:identifier><dc:title>UI Oracle</dc:title><dc:creator>CrossPoint Test</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="nav" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/><item id="two" href="two.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/></spine></package>''',
        'nav.xhtml': '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="one.xhtml">First chapter</a></li><li><a href="two.xhtml">Last chapter</a></li></ol></nav></body></html>',
        'one.xhtml': '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><h1>Oracle</h1><p>Oracle reader screen with a <a epub:type="noteref" href="two.xhtml#note">footnote</a> and <a epub:type="noteref" href="two.xhtml#note2">second note</a>.</p>' + '<p>Oracle text for selection, bookmarks, clippings and dictionary lookup. This deterministic paragraph has no private content.</p>' * 8 + '</body></html>',
        'two.xhtml': '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><h1>Last chapter</h1><aside epub:type="footnote" id="note"><p>Oracle footnote definition.</p></aside><p>The end of the test book.</p><aside epub:type="footnote" id="note2"><p>Second oracle note.</p></aside></body></html>',
    }
    files['book.opf'] = files['book.opf'].replace('<dc:title>UI Oracle</dc:title>', '<dc:title>' + html.escape(title) + '</dc:title>')
    files['nav.xhtml'] = files['nav.xhtml'].replace('First chapter</a>', html.escape(chapter) + '</a>')
    if cover is not None:
        item = '<item id="image" properties="cover-image" href="test.jpg" media-type="image/jpeg"/>'
        files['book.opf'] = files['book.opf'].replace(
            '</metadata>', '<meta name="cover" content="image"/></metadata>').replace('</manifest>', item + '</manifest>')
        files['one.xhtml'] = files['one.xhtml'].split('<body>')[0] + '<body><p>Cover test.</p></body></html>'
    with zipfile.ZipFile(path, 'w') as archive:
        for name, value in files.items():
            info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_STORED if name == 'mimetype' else zipfile.ZIP_DEFLATED
            archive.writestr(info, value)
        if cover is not None:
            archive.writestr(zipfile.ZipInfo('test.jpg', (2026, 1, 1, 0, 0, 0)), cover)


def bitmap(path, overlay=False):
    width, height = 96, 128
    channels = 4 if overlay else 3
    size = width * height * channels
    header = struct.pack('<2sIHHI', b'BM', 54 + size, 0, 0, 54)
    header += struct.pack('<IiiHHIIiiII', 40, width, height, 1, channels * 8, 0, size, 2835, 2835, 0, 0)
    data = bytearray()
    for y in range(height):
        for x in range(width):
            value = ((x // 24 + y // 32) % 4) * 85
            data.extend([value] * 3)
            if overlay:
                data.append(128 if x < width // 2 else 255)
    path.write_bytes(header + data)


def mono_bitmap(path, width=97, height=123):
    stride = ((width + 31) // 32) * 4
    data = bytes((i * 29 + 37) & 255 for i in range(stride * height))
    header = struct.pack('<2sIHHI', b'BM', 62 + len(data), 0, 0, 62)
    header += struct.pack('<IiiHHIIiiII', 40, width, height, 1, 1, 0, len(data), 2835, 2835, 2, 0)
    path.write_bytes(header + bytes((0, 0, 0, 0, 255, 255, 255, 0)) + data)


def cover_png(path):
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    width, height = 96, 128
    rows = b''.join(b'\0' + bytes(((x // 24 + y // 32) % 4) * 85 for x in range(width))
                    for y in range(height))
    path.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 0, 0, 0, 0))
                     + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b''))


PNG_KINDS = {'gray1': (0, 1), 'gray8': (0, 8), 'rgb': (2, 8), 'graya': (4, 8), 'rgba': (6, 8)}


def overlay_png(path, kind, width, height):
    """A sleep overlay of any size. `graya` and `rgba` have clear, half clear and solid parts.

    The noise in the gray levels keeps the file from being a few repeated bytes, as in a photo.
    """
    def chunk(name, data):
        return struct.pack('>I', len(data)) + name + data + struct.pack('>I', zlib.crc32(name + data))
    color, depth = PNG_KINDS[kind]
    rows, noise = bytearray(), 1
    for y in range(height):
        gray, alpha = bytearray(), bytearray()
        for x in range(width):
            noise = (noise * 1103515245 + 12345) & 0x7fffffff
            tile = (x * 8 // width + y * 8 // height) % 4
            gray.append(min(255, tile * 80 + (noise >> 16) % 24))
            # Columns of the picture: clear, solid, half clear, solid.
            alpha.append((0, 255, 128, 255)[x * 4 // width])
        rows.append(0)
        if kind == 'gray1':
            bits = int(''.join('1' if g >= 128 else '0' for g in gray).ljust(-(-width // 8) * 8, '0'), 2)
            rows += bits.to_bytes(-(-width // 8), 'big')
        else:
            samples = [gray] * (3 if kind.startswith('rgb') else 1) + [alpha] * kind.endswith('a')
            rows += bytes(v for pixel in zip(*samples) for v in pixel)
    path.write_bytes(b'\x89PNG\r\n\x1a\n'
                     + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, depth, color, 0, 0, 0))
                     + chunk(b'IDAT', zlib.compress(bytes(rows))) + chunk(b'IEND', b''))


def viewer_pattern():
    script = Path(__file__).resolve().parents[2] / 'scripts/generate_device_control_fixtures.py'
    spec = importlib.util.spec_from_file_location('device_fixtures', script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.png(128, 96, module.pattern_pixels())


def edit_epub(path, change):
    """Rewrite a generated book after `change` edited its {name: bytes}."""
    with zipfile.ZipFile(path) as archive:
        files = {info.filename: archive.read(info) for info in archive.infolist()}
    change(files)
    with zipfile.ZipFile(path, 'w') as archive:
        for name, value in files.items():
            info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_STORED if name == 'mimetype' else zipfile.ZIP_DEFLATED
            archive.writestr(info, value)


def protect(files):
    """Mark the first chapter as encrypted with an unknown license. No key and no protected text exist."""
    files['META-INF/rights.xml'] = b'<rights/>'
    files['META-INF/encryption.xml'] = (
        b'<?xml version="1.0"?><encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" '
        b'xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData><enc:EncryptionMethod '
        b'Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/><enc:CipherData>'
        b'<enc:CipherReference URI="one.xhtml"/></enc:CipherData></enc:EncryptedData></encryption>')


def gif_cover(files):
    files['cover.gif'] = (TESTS / 'page_image_pin/fixtures/tiny.gif').read_bytes()
    files['book.opf'] = files['book.opf'].replace(
        b'</metadata>', b'<meta name="cover" content="image"/></metadata>').replace(
        b'</manifest>', b'<item id="image" properties="cover-image" href="cover.gif" media-type="image/gif"/></manifest>')


def uneven_pages(files):
    """Pages 1 and 3 need digits, brackets and capitals that the pages after them do not have."""
    dense = '<p>In 1984 the reader [Q7] found 23 items (30, 45, 56, 67, 78, 89) at KM 12; see WXYZ and BJV.</p>' * 3
    plain = '<p>a footnote and the second note text for dictionary lookup, all in lower case words.</p>' * 4
    head = files['one.xhtml'].split(b'<body>')[0]
    files['one.xhtml'] = head + b'<body>' + dense.encode() + b''.join(
        b'<div style="page-break-before:always">' + page.encode() + b'</div>' for page in (plain, dense, plain)
    ) + b'</body></html>'


def extend(root, assets, extra):
    """One `+extra` of a fixture name: change a staged file or add one."""
    name, _, value = extra.partition(':')
    book = root / 'Oracle.epub'
    if name == 'book':  # a public test book in place of the generated one
        shutil.copyfile(TESTS / 'epubs' / (value + '.epub'), book)
    elif name == 'protected':
        edit_epub(book, protect)
    elif name == 'gif-cover':
        edit_epub(book, gif_cover)
    elif name == 'uneven-pages':
        edit_epub(book, uneven_pages)
    elif name == 'damaged':  # the end of the file is missing
        path = root / value
        data = path.read_bytes()
        path.write_bytes(data[:len(data) // 3])
    elif name == 'overlay':
        bitmap(root / 'sleep-overlay.bmp', overlay=True)
        return [(root / 'sleep-overlay.bmp', '/')]
    elif name == 'overlay-png':  # overlay-png:KIND-WIDTHxHEIGHT
        kind, _, size = value.partition('-')
        overlay_png(root / 'sleep-overlay.png', kind, *map(int, size.split('x')))
        return [(root / 'sleep-overlay.png', '/')]
    elif name in ('sd-font', 'sd-ui-font'):
        folder = root / 'NotoSans'
        folder.mkdir()
        with gzip.open(TESTS / 'text_golden/fonts/NotoSans_14.cpfont.gz') as font:
            data = font.read()
        # The interface asks for its three sizes by file name.
        for size in (14,) if name == 'sd-font' else (8, 10, 12):
            (folder / f'NotoSans_{size}.cpfont').write_bytes(data)
        return [(folder, '/.fonts')]
    elif name == 'blocked':  # a save of this settings file fails: a folder has the name of its temporary file
        folder = root / (value + '.tmp')
        folder.mkdir()
        (folder / 'keep.txt').write_text('This folder must stay.\n')
        return [(folder, '/.crosspoint')]
    else:
        raise ValueError(f'Unknown fixture part: {extra}')
    return []


def prepare(case, kind):
    """`BASE+EXTRA+...` stages the base fixture and then applies each extra."""
    kind, *extras = kind.split('+')
    assets = prepare_base(case, kind)
    for extra in extras:
        assets = assets + extend(case / 'assets', assets, extra)
    return assets


def prepare_base(case, kind):
    root = case / 'assets'
    root.mkdir()
    if kind.startswith('entry-'):
        name = kind.removeprefix('entry-')
        allowed = {'wifi-save', 'wifi-forget', 'details-plain', 'details-html', 'details-cover', 'frontlight-mono', 'frontlight-warm',
                   'unknown', 'oversized', 'settings-home-button', 'opds-browse', 'opds-empty',
                   'opds-error', 'opds-loading', 'opds-download', 'opds-bytes', 'opds-auth', 'plugin-browse', 'plugin-xml', 'plugin-lists', 'plugin-empty', 'plugin-error', 'plugin-loading', 'plugin-wifi', 'plugin-search', 'plugin-download', 'plugin-done', 'plugin-no-token', 'plugin-auth', 'hub-download', 'hub-done', 'hub-error', 'hub-loading',
                   'kosync-hash', 'kosync-fetch', 'kosync-clippings', 'kosync-uploading', 'kosync-uploaded', 'kosync-synced', 'kosync-missing', 'kosync-credentials', 'kosync-failed', 'kosync-result', 'koauth-busy', 'koauth-success', 'koauth-failed', 'koauth-signup-busy', 'koauth-signup-success', 'koauth-signup-failed'}
        update_cases = {f'upd-{family}-{phase}' for family, phases in
                        [('ota', range(1, 7)), ('sd', range(6)), ('cache', range(4)), ('font', range(1, 7))]
                        for phase in phases}
        if name not in allowed | update_cases:
            raise ValueError(f'Unknown activity fixture: {kind}')
        selector = root / 'ui-oracle-case.txt'
        selector.write_text('x' * 32 if name == 'oversized' else name)
        assets = [(selector, '/.crosspoint')]
        if name == 'wifi-forget':
            credential = root / 'wifi.json'
            credential.write_text('{"credentials":[{"ssid":"1","password":"fixture-password"}]}\n')
            assets.append((credential, '/.crosspoint'))
        if name.startswith('kosync-'):
            epub(root / 'Oracle.epub')
            assets.append((root / 'Oracle.epub', '/'))
        if name == 'details-cover':
            cover_png(root / 'OracleCover.png')
            assets.append((root / 'OracleCover.png', '/'))
        return assets
    if kind == 'empty':
        return []
    if kind == 'sleep-overlay':
        bitmap(root / 'sleep-overlay.bmp', overlay=True)
        return [(root / 'sleep-overlay.bmp', '/')]
    if kind == 'plugin':
        plugin = root / 'oracle'
        plugin.mkdir()
        (plugin / 'manifest.json').write_text('{"title":"Oracle Plugin","description":"Offline UI fixture"}\n')
        (plugin / 'README.md').write_text('Oracle plugin instructions.\n\nThis synthetic plugin has no executable code or network requests.\n')
        return [(plugin, '/.crosspoint/plugins')]
    status_titles = {
        'reader-status-long': 'A long book title that must fit between the clock, battery and progress clusters',
        'reader-status-rtl': 'עברית العربية — A mixed title',
        'reader-status-cjk': '한글 책 제목 — 읽기와 페이지 넘기기',
    }
    long_definition = kind == 'reader-long-definition'
    if long_definition:
        kind = 'reader'
    title = status_titles.get(kind)
    if title is not None:
        kind = 'reader'
    if kind in ('reader', 'reader-next', 'files', 'library'):
        epub(root / 'Oracle.epub', title or 'UI Oracle', title or 'First chapter')
    if kind in ('reader', 'reader-next'):
        dictionary = root / 'Oracle'
        dictionary.mkdir()
        words = sorted(set('oracle reader screen with a footnote and second note text for selection bookmarks clippings and dictionary lookup this deterministic paragraph has no private content'.split()))
        idx = bytearray()
        definitions = bytearray()
        for word in words:
            definition = (word + ': a deterministic test definition.').encode()
            if long_definition:
                # Short numbered lines make the first and last pages visible at any rotation.
                definition = (word + ':\n' + '\n'.join(f'Example {i}' for i in range(1, 35))).encode()
            idx.extend(word.encode() + b'\0' + struct.pack('>II', len(definitions), len(definition)))
            definitions.extend(definition)
        (dictionary / 'Oracle.idx').write_bytes(idx)
        (dictionary / 'Oracle.dict').write_bytes(definitions)
        (dictionary / 'Oracle.ifo').write_text("StarDict's dict ifo file\nversion=2.4.2\nbookname=Oracle\nwordcount=" + str(len(words)) + '\nidxfilesize=' + str(len(idx)) + '\nsametypesequence=m\n')
        assets = [(root / 'Oracle.epub', '/'), (dictionary, '/.dictionaries')]
        if kind == 'reader-next':
            epub(root / 'ZZNext.epub')
            assets.append((root / 'ZZNext.epub', '/'))
        return assets
    if kind == 'image-png':
        bitmap(root / 'pattern.bmp')
        (root / 'pattern.png').write_bytes(viewer_pattern())
    if kind in ('image', 'image-siblings', 'sleep-custom'):
        if kind == 'sleep-custom':
            bitmap(root / 'sleep.bmp')
            return [(root / 'sleep.bmp', '/')]
        bitmap(root / 'Image.bmp')
        if kind == 'image-siblings':
            bitmap(root / 'Second.bmp')
            data = bytearray((root / 'Second.bmp').read_bytes())
            data[54:] = bytes(255 - value for value in data[54:])
            (root / 'Second.bmp').write_bytes(data)
    if kind == 'broken-book':
        (root / 'Broken.epub').write_bytes(b'not a zip')
    if kind == 'firmware':
        (root / 'Invalid.bin').write_bytes(b'not firmware')
    if kind == 'home-cold-covers':
        with tarfile.open(Path(__file__).resolve().parents[1] / 'image_golden/corpus.tar.gz') as archive:
            cover = archive.extractfile('epub-0c85c13d85425f37.jpg').read()
        epub(root / 'Oracle.epub', cover=cover)
        (root / 'Oracle.jpg').write_bytes(cover)
        (root / 'Oracle.txt').write_text(
            'Oracle reader screen. This deterministic paragraph has no private content.\n\n' * 80)
    if kind in ('xtc', 'xtc-gray', 'xtc-gray-full', 'home-cold-covers'):
        spec = importlib.util.spec_from_file_location('xtc_fixture', Path(__file__).resolve().parents[1] / 'xtc_diff/generate.py')
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        width, height = (528, 792) if kind == 'xtc-gray-full' else (480, 800)
        depth = 2 if kind.startswith('xtc-gray') else 1
        (root / 'Oracle.xtc').write_bytes(module.book(depth=depth, width=width, height=height))
    return [(p, '/') for p in sorted(root.iterdir())]
