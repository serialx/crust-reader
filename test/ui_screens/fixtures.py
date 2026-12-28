"""Small public, synthetic fixtures generated outside the source tree."""
import gzip
import importlib.util
import html
import json
import shutil
import struct
import tarfile
import zipfile
import zlib
from pathlib import Path

TESTS = Path(__file__).resolve().parents[1]
HEAP_TABLES = 16 * 1024  # heap_source of Limits::INTERNAL in rust/crates/xp-shape/src/host.rs: a C3 board needs its flash slots for larger shaping tables.
INDIC_FONT = Path(__file__).resolve().parent / 'fonts/IndicTest_14.cpfont.gz'
INDIC_LANGUAGE = 'mr'  # Marathi has its own forms of two letters in this text, U+0932 and U+0936.
INDIC_FILE, INDIC_CHAPTER = 'मराठी पुस्तक', 'प्रार्थना'
# Eight more names for a file list, from words of the pages below that the card font has.
INDIC_NAMES = ['एक छोटे पुस्तक', 'विद्यार्थी पत्रिका', 'श्री कृष्णाने', 'संस्कृतमध्ये ज्ञान', 'क्षेत्राचे पुस्तक',
               'कीर्ती आणि शक्ती', 'वर्षानुवर्षे', 'प्रार्थनेनंतर वाचतात']
# The pages of the Indic book: paragraphs of (style tags, text). Each style has another script, because each
# style of a card font has its own shaping tables. After a change make a new font with indic_font.py.
INDIC_PAGES = [
    [[('', 'हे एक छोटे मराठी पुस्तक आहे.')],
     [('b', 'ഇത് ഒരു മലയാളം പുസ്തകമാണ്.')],
     [('i', 'இது ஒரு தமிழ் நூல்.')],
     [('b i', 'මෙය සිංහල පොතකි.')],
     # The style changes inside a line. Two-part vowels stand around their letter.
     [('', 'विद्यार्थी प्रार्थनेनंतर पत्रिका वाचतात.'),
      ('b', 'കൊടി, കോഴി, കൌതുകം, സ്ത്രീ, പ്രേമം, ക്രമം.'),
      ('i', 'கொடி, கோயில், கௌரி, பொன்னியின் செல்வன்.'),
      ('b i', 'ශ්\u200dරී ලංකාව, කෝටිය, කෞතුක, ධර්\u200dම ක්\u200dරම.'),
      ('', 'श्री कृष्णाने संस्कृतमध्ये क्षेत्राचे ज्ञान मिळवले.')]],
    # Joiners, a nukta, digits, signs without a letter, a word that the font has no letters for (Bengali),
    # and a word that is wider than the page.
    [[('', 'त्यांनी वर्षानुवर्षे कीर्ती आणि शक्ती मिळवली.')],
     [('', 'शक्\u200cतिशाली, दर्\u200dया, क़िला, ९८५, ि, ्र, বাংলা')],
     [('b', 'കർമ്മം, ചക്ക, ൎക')],
     [('i', 'க்ஷமா, ஸ்ரீ, கை')],
     [('b i', 'ක්\u200dෂ, කි, කූ')],
     [('', 'निरन्तरान्धकारितदिगन्तरकन्दलदमन्दसुधारसबिन्दुसान्द्रतरघनाघनवृन्द')]],
]
# A Telugu book. Its font has a lookup that starts a lookup that starts another one, for the sign below a letter
# in the first word of the file name and in most other words. After a change make a new font with indic_font.py.
NESTED_FONT = Path(__file__).resolve().parent / 'fonts/IndicNested_14.cpfont.gz'
DEEP_FONT = Path(__file__).resolve().parent / 'fonts/IndicDeep_14.cpfont.gz'
NESTED_FILE, NESTED_CHAPTER = 'ప్రేమ శ్రీ ఆంధ్రప్రదేశ్', 'ప్రార్థన'
NESTED_PAGE = ['ఇది ఒక చిన్న తెలుగు పుస్తకం.', 'శ్రీ కృష్ణ ప్రార్థన, క్షేత్రం, రాష్ట్రం, స్త్రీ.',
               'ముఖ్యమంత్రి కార్యక్రమం ఆంధ్రప్రదేశ్ స్వాతంత్ర్యం.', 'బ్రహ్మ, ప్రేమ, కైలాసం, సౌందర్యం.']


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


def large_bitmaps(root):
    """Two pictures that the viewer must make smaller: colors, stored bottom-up, and black and white, stored top-down."""
    def header(width, height, bits, palette=b''):
        row = (width * bits + 31) // 32 * 4
        return struct.pack('<2sIHHIIiiHHIIiiII', b'BM', 54 + len(palette) + row * abs(height), 0, 0, 54 + len(palette),
                           40, width, height, 1, bits, 0, row * abs(height), 2835, 2835, len(palette) // 4, 0) + palette
    # Blocks of the four gray levels and slopes of blue, green and red between them.
    rows = []
    for y in range(900):
        row = bytearray()
        for x in range(600):
            block = ((x // 50 + y // 75) % 4) * 85
            row += bytes([block] * 3 if (x // 100 + y // 150) % 2 else [x * 255 // 599, y * 255 // 899, (x + y) % 256])
        rows.append(bytes(row))
    (root / 'Image.bmp').write_bytes(header(600, 900, 24) + b''.join(rows))
    # Stripes of one to eight pixels. A smaller picture must join or drop some of them.
    rows = [bytes(sum(0x80 >> bit for bit in range(8) if (x * 8 + bit + y) // (1 + y // 163) % 2)
                  for x in range(125)) + bytes(3) for y in range(1300)]
    (root / 'Mono.bmp').write_bytes(header(1000, -1300, 1, bytes(4) + b'\xff\xff\xff\0') + b''.join(rows))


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


def indexed_dictionary(folder, broken=False):
    """Inline fields, two meanings of one synonym, and enough index data to yield."""
    data = b'mA word introducing a purpose.\0mA word indicating a recipient.\0'
    second = data.index(b'\0') + 1
    index = bytearray()
    for n in range(4096):
        index.extend(f'entry{n:04}'.encode() + b'\0' + struct.pack('>II', 0, second))
    index.extend(b'purpose\0' + struct.pack('>II', 0, second))
    index.extend(b'recipient\0' + struct.pack('>II', second, len(data) - second))
    (folder / 'Oracle.idx').write_bytes(index)
    (folder / 'Oracle.syn').write_bytes(b'for\0' + struct.pack('>I', 4096) + b'for\0' + struct.pack('>I', 4097))
    (folder / 'Oracle.ifo').write_text("StarDict's dict ifo file\nversion=2.4.2\nbookname=Oracle\n"
                                       f"wordcount=4098\nsynwordcount=2\nidxfilesize={len(index)}\n")
    # One random-access chunk. The table counts compressed bytes up to the full flush.
    compressor = zlib.compressobj(wbits=-15)
    chunk = compressor.compress(data) + compressor.flush(zlib.Z_FULL_FLUSH)
    header = struct.pack('<BBBBIBBH2sHHHHH', 31, 139, 8, 4, 0, 0, 255, 12, b'RA', 8, 1, 1024, 1, len(chunk))
    trailer = compressor.flush() + struct.pack('<II', zlib.crc32(data), len(data))
    (folder / 'Oracle.dict.dz').write_bytes(header if broken else header + chunk + trailer)


def stylesheets(files):
    """Include both duplicate sheets and a font face whose file is absent."""
    files['one.css'] = files['copy.css'] = b'p { margin: 0; }'
    files['two.css'] = b'@font-face { font-family: Oracle; src: url(oracle.ttf); } h1 { font-weight: bold; }'
    files['one.xhtml'] = files['one.xhtml'].replace(
        b'<body>', b'<head><link rel="stylesheet" href="one.css"/><link rel="stylesheet" href="two.css"/></head><body>')


def numbered_series(files):
    files['book.opf'] = files['book.opf'].replace(
        b'</metadata>', b'<meta name="calibre:series" content="Oracle"/>'
        b'<meta name="calibre:series_index" content="2.5"/></metadata>')


def large_chapter(files):
    # Exceed the 96 KiB popup threshold with a small amount of layout work.
    padding = (b'<!--' + b'.' * 993 + b'-->') * 100 + b'<!---->'
    files['one.xhtml'] = files['one.xhtml'].replace(b'<body>', b'<body>' + padding)


def synced_clipping(root):
    """One v4 entry for /Oracle.epub and a torn tail after a prior deletion."""
    folder = root / 'clippings'
    folder.mkdir()
    path = folder / 'epub_3902228356.bin'  # X3 path hash
    header = struct.pack('<BH', 4, 1)
    for field in (b'UI Oracle', b'Public Test', b'/Oracle.epub'):
        header += struct.pack('<I', len(field)) + field
    # codec.rs write_record, followed by the counted passage.
    row = struct.pack('<8H4IQB65s48s', 0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 6, 1, 0, b'current', b'First chapter')
    path.write_bytes(header + row + struct.pack('<H', 6) + b'Oracle')
    path.with_suffix('.bin.deleted').write_bytes(struct.pack('<65s', b'previous') + b'tail')
    return [(folder, '/.crosspoint')]


def uneven_pages(files):
    """Pages 1 and 3 need digits, brackets and capitals that the pages after them do not have."""
    dense = '<p>In 1984 the reader [Q7] found 23 items (30, 45, 56, 67, 78, 89) at KM 12; see WXYZ and BJV.</p>' * 3
    plain = '<p>a footnote and the second note text for dictionary lookup, all in lower case words.</p>' * 4
    head = files['one.xhtml'].split(b'<body>')[0]
    files['one.xhtml'] = head + b'<body>' + dense.encode() + b''.join(
        b'<div style="page-break-before:always">' + page.encode() + b'</div>' for page in (plain, dense, plain)
    ) + b'</body></html>'


def indic_text(tags):
    """The words of the Indic book in one style. The names of the file and the chapter have no style."""
    runs = [run for page in INDIC_PAGES for paragraph in page for run in paragraph]
    return ' '.join(text for style, text in [('', INDIC_FILE), ('', INDIC_CHAPTER), *runs] if style == tags)


def nested_text():
    return ' '.join([NESTED_FILE, NESTED_CHAPTER, *NESTED_PAGE])


def nested_book(files):
    head = files['one.xhtml'].split(b'<body>')[0]
    files['one.xhtml'] = head + ('<body>' + ''.join(f'<p>{text}</p>' for text in NESTED_PAGE) + '</body></html>').encode()
    files['nav.xhtml'] = files['nav.xhtml'].replace(b'First chapter', NESTED_CHAPTER.encode())
    files['book.opf'] = files['book.opf'].replace(b'>en</dc:language>', b'>te</dc:language>')


def indic_book(files):
    def styled(tags, text):
        for tag in tags.split():
            text = f'<{tag}>{text}</{tag}>'
        return text

    pages = [''.join('<p>' + ' '.join(styled(*run) for run in paragraph) + '</p>' for paragraph in page)
             for page in INDIC_PAGES]
    head = files['one.xhtml'].split(b'<body>')[0]
    files['one.xhtml'] = head + b'<body>' + ''.join(
        [pages[0]] + [f'<div style="page-break-before:always">{page}</div>' for page in pages[1:]]).encode() + b'</body></html>'
    files['nav.xhtml'] = files['nav.xhtml'].replace(b'First chapter', INDIC_CHAPTER.encode())
    files['book.opf'] = files['book.opf'].replace(b'>en</dc:language>', f'>{INDIC_LANGUAGE}</dc:language>'.encode())


def shaping_sections(font):
    """(style record, offset, size of the tables) for each style of a .cpfont that has shaping tables."""
    records = [32 * (style + 1) for style in range(font[12])]
    offsets = [(record, struct.unpack_from('<I', font, record + 28)[0]) for record in records]
    return [(record, offset, struct.unpack_from('<I', font, offset + 12)[0]) for record, offset in offsets if offset]


def large_tables(font):
    """The same font, but zeros after the tables of each style make them too large for a C3 board.

    The Noto fonts of most Indic scripts have such tables.
    """
    font = bytearray(font)
    for record, offset, size in shaping_sections(font):
        tables = font[offset + 20:offset + 20 + size].ljust(HEAP_TABLES + 4, b'\0')
        checksum = 0x811c9dc5  # FNV-1a, as in fnv1a32() of lib/EpdFont/scripts/shaping_blob.py
        for byte in tables:
            checksum = (checksum ^ byte) * 0x01000193 & 0xffffffff
        struct.pack_into('<I', font, record + 28, len(font))
        font += font[offset:offset + 12] + struct.pack('<II', len(tables), checksum) + tables
    return bytes(font)


def extend(root, assets, extra):
    """One `+extra` of a fixture name: change a staged file or add one."""
    name, _, value = extra.partition(':')
    book = root / 'Oracle.epub'
    if name == 'book':  # a public test book in place of the generated one
        shutil.copyfile(TESTS / 'epubs' / (value + '.epub'), book)
    elif name == 'stylesheets':
        edit_epub(book, stylesheets)
    elif name == 'synced-clipping':
        return synced_clipping(root)
    elif name == 'malformed-chapter':
        # A mismatched closing tag fails while building the section, after the book opens.
        edit_epub(book, lambda files: files.update({'one.xhtml': b'<html><body><p>Oracle</body></html>'}))
    elif name == 'large-chapter':
        edit_epub(book, large_chapter)
    elif name == 'html-entry':
        dictionary = root / 'Oracle'
        data = b'<p>A &copy; public <b>definition</b>.</p>'
        idx = b'for\0' + struct.pack('>II', 0, len(data))
        (dictionary / 'Oracle.idx').write_bytes(idx)
        (dictionary / 'Oracle.dict').write_bytes(data)
        (dictionary / 'Oracle.ifo').write_text("StarDict's dict ifo file\nversion=2.4.2\nbookname=Oracle\n"
                                              f"wordcount=1\nidxfilesize={len(idx)}\nsametypesequence=h\n")
    elif name in ('partition', 'dictionary-folders'):
        if name == 'dictionary-folders':
            # Oracle is the template. Only the 64 ordered copies go on the card.
            assets.remove((root / 'Oracle', '/.dictionaries'))
        # Every median of entries 1, middle and last leaves just two low
        # numbers on the left. The depth limit forces the heap sort fallback.
        order = list(range(64))
        for start in range(22, -1, -2):
            mid = (64 + start) // 2
            order[start], order[mid] = order[mid], order[start]
            order[start + 1], order[mid] = order[mid], order[start + 1]
        assets = []
        for i in order:
            if name == 'dictionary-folders':
                folder = root / f'Part{i:02}'
                shutil.copytree(root / 'Oracle', folder)
                assets.append((folder, '/.dictionaries'))
                continue
            path = root / f'Part{i:02}.txt'
            path.write_text('Public test')
            assets.append((path, '/'))
        return assets
    elif name == 'vocabulary':
        edit_epub(book, numbered_series)
        vocab = root / 'vocabulary.jsonl'
        vocab.write_bytes(b'{"word":"previous"}')
        return [(vocab, '/')]
    elif name in ('notes-blocked', 'folder', 'cache'):
        folder = root / {'notes-blocked': 'vocabulary.jsonl', 'folder': 'Empty',
                         'cache': 'epub_3902228356_1655_1570522392'}[name]
        folder.mkdir()
        if name != 'folder':
            (folder / 'keep.txt').write_text('Public fixture')
        return [(folder, '/.crosspoint' if name == 'cache' else '/')]
    elif name == 'bad-book':
        bad = root / 'Broken.epub'
        bad.write_bytes(b'not a zip')
        return [(bad, '/')]
    elif name == 'stem':
        def plural(files):
            files['one.xhtml'] = files['one.xhtml'].replace(b' for ', b' readers ')
        edit_epub(book, plural)
    elif name == 'offsets':
        with (root / 'Oracle/Oracle.ifo').open('ab') as metadata:
            metadata.write(b'idxoffsetbits=64\n')
    elif name in ('dictzip', 'dictzip-broken'):
        dictionary = root / 'Oracle'
        (dictionary / 'Oracle.dict').unlink()
        indexed_dictionary(dictionary, name == 'dictzip-broken')
    elif name == 'next-books':
        for i in range(3):
            epub(root / f'Volume{i}.epub', title=f'Volume {i}')
        return [(p, '/') for p in sorted(root.glob('Volume*.epub'))]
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
    elif name in ('indic-book', 'nested-book'):
        edit, title = (indic_book, INDIC_FILE) if name == 'indic-book' else (nested_book, NESTED_FILE)
        edit_epub(book, edit)
        assets[assets.index((book, '/'))] = (book.rename(root / (title + '.epub')), '/')
    elif name == 'indic-files':
        return [(Path(shutil.copy(book, root / (title + '.epub'))), '/') for title in INDIC_NAMES]
    elif name in ('indic-font', 'indic-large-font', 'nested-font', 'deep-font'):
        source, family = {'nested-font': (NESTED_FONT, 'IndicNested'), 'deep-font': (DEEP_FONT, 'IndicDeep')}.get(
            name, (INDIC_FONT, 'IndicTest'))
        folder = root / family
        folder.mkdir()
        with gzip.open(source) as font:
            data = font.read()
        if name == 'indic-large-font':
            data = large_tables(data)
        # The interface asks for its three sizes by file name.
        for size in (8, 10, 12, 14):
            (folder / f'{family}_{size}.cpfont').write_bytes(data)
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


def daily_card(root, count):
    """Three Covers with file-backed title metrics and a Korean reader page."""
    source = Path(__file__).resolve().parent / 'fonts/Dalbit'
    family = root / 'Dalbit'
    family.mkdir()
    for path in sorted(source.glob('*.cpfont.gz')):
        (family / path.stem).write_bytes(gzip.decompress(path.read_bytes()))
    paragraphs = ''.join(f'<p>{html.escape(line)}</p>' for line in (source / 'page.txt').read_text().splitlines())

    def korean(files):
        files['book.opf'] = (files['book.opf'].replace(b'>en<', b'>ko<')
                             .replace(b'CrossPoint Test', '현진건'.encode()))
        page = files['one.xhtml'].decode().split('<body>')[0].replace('lang="en"', 'lang="ko"')
        files['one.xhtml'] = (page + '<body><h2>운수 좋은 날</h2>' + paragraphs * 4 + '</body></html>').encode()

    assets = [(family, '/.fonts')]
    recent = []
    with zipfile.ZipFile(TESTS / 'epubs/test_jpeg_images.epub') as archive:
        pictures = ('scaling', 'gradient', 'grayscale')
        for i, picture in enumerate(pictures[:count], 1):
            book = root / f'Story{i}.epub'
            title = f'운수 좋은 날 {i}'
            epub(book, title, title, cover=archive.read(f'OEBPS/images/{picture}_test.jpg'))
            edit_epub(book, korean)
            assets.append((book, '/'))
            # A missing thumbnail makes Home generate the real cover before Power.
            recent.append(dict(title=title, path='/' + book.name, author='현진건',
                               coverBmpPath=f'/.crosspoint/missing_epub_{i}/thumb_[HEIGHT].bmp'))
    path = root / 'recent.json'
    path.write_text(json.dumps({'books': recent}))
    return [*assets, (path, '/.crosspoint')]


def prepare_base(case, kind):
    root = case / 'assets'
    root.mkdir()
    if kind in ('daily-2', 'daily-3'):
        return daily_card(root, int(kind[-1]))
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
    if kind == 'plugin-locations':
        assets = []
        for i, target in enumerate(('/.crosspoint/plugins', '/plugins', '/.plugins')):
            for name in (f'public{i}', 'shadow'):
                folder = root / str(i) / name
                folder.mkdir(parents=True)
                (folder / 'manifest.json').write_text('{"title":"%s at %d"}' % (name, i))
                if i == 0 and name == 'shadow':
                    marker = folder / '.installing'
                    marker.touch()
                    assets.append((marker, target + '/shadow'))
                elif i == 1:
                    (folder / 'plugin.js').write_text('// Browser fixture')
                elif i == 2:
                    (folder / 'device.json').write_text('{"events":')
                assets.append((folder, target))
        return assets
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
    if kind == 'image-large':
        large_bitmaps(root)
    if kind == 'image-jpeg':
        # A public test cover, 536x800, so it is larger than both screens.
        with tarfile.open(Path(__file__).resolve().parents[1] / 'image_golden/corpus.tar.gz') as archive:
            (root / 'Image.jpg').write_bytes(archive.extractfile('epub-0d75d3cbd648a691.jpg').read())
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
    if kind in ('xtc', 'xtc-small', 'xtc-gray', 'xtc-gray-full', 'home-cold-covers'):
        spec = importlib.util.spec_from_file_location('xtc_fixture', Path(__file__).resolve().parents[1] / 'xtc_diff/generate.py')
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        width, height = (528, 792) if kind == 'xtc-gray-full' else (480, 800)
        if kind == 'xtc-small':
            width, height = 64, 96
        depth = 2 if kind.startswith('xtc-gray') else 1
        (root / 'Oracle.xtc').write_bytes(module.book(depth=depth, width=width, height=height))
    return [(p, '/') for p in sorted(root.iterdir())]
