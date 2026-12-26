#!/usr/bin/env python3
"""Synthetic EPUBs with a published test key, never real book or device keys."""
from pathlib import Path
import argparse, struct, subprocess, zipfile, zlib

TEST_KEY = bytes(range(16))
CHAPTER = b'<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Public protection test</title></head><body><h1>Public protection test</h1>' + b'<p>The same words must appear before and after the reader port.</p>' * 100 + b'</body></html>'
CONTAINER = b'<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>'
OPF = b'<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">public-r3b-test</dc:identifier><dc:title>Public protection test</dc:title><dc:creator>Test generator</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="chapter"/></spine></package>'

def generate(out):
    out.mkdir(parents=True, exist_ok=True)
    compressed = zlib.compress(CHAPTER, wbits=-15)
    padded = compressed + bytes([16-len(compressed)%16]) * (16-len(compressed)%16)
    iv = bytes(range(16, 32))
    encrypt = subprocess.run(['openssl', 'enc', '-aes-128-cbc', '-nopad',
                              '-K', TEST_KEY.hex(), '-iv', iv.hex()],
                             input=padded, capture_output=True)
    if encrypt.returncode:
        raise RuntimeError('OpenSSL failed to encrypt the public test fixture')
    encrypted = iv + encrypt.stdout
    manifest = f'''<?xml version="1.0"?><encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><EncryptedData xmlns="http://www.w3.org/2001/04/xmlenc#"><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/><CipherData><CipherReference URI="OPS/chapter.xhtml"/></CipherData><EncryptionProperties><EncryptionProperty><Compression xmlns="http://www.idpf.org/2016/encryption#compression" Method="8" OriginalLength="{len(CHAPTER)}"/></EncryptionProperty></EncryptionProperties></EncryptedData></encryption>'''.encode()
    for kind in ('protected', 'plain', 'unsupported', 'bad-xml', 'corrupt-content', 'plain-spine'):
        with zipfile.ZipFile(out / (kind+'.epub'), 'w') as book:
            book.writestr('mimetype', 'application/epub+zip')
            book.writestr('META-INF/container.xml', CONTAINER)
            book.writestr('OPS/package.opf', OPF)
            book.writestr('OPS/chapter.xhtml', CHAPTER if kind in ('plain','unsupported','plain-spine') else encrypted[:-8] if kind=='corrupt-content' else encrypted)
            if kind != 'plain':
                data = manifest.replace(b'aes128-cbc', b'unsupported') if kind=='unsupported' else b'<encryption><broken' if kind=='bad-xml' else manifest
                if kind == 'plain-spine':
                    data = data.replace(b'OPS/chapter.xhtml', b'OPS/aux.bin')
                    book.writestr('OPS/aux.bin', encrypted)
                book.writestr('META-INF/encryption.xml', data, compress_type=zipfile.ZIP_DEFLATED)
    # Reuse the encrypted public block to exercise multiple stored chunks,
    # an overlong split tag and the long ZIP comment fallback.
    for kind in ('stored', 'split-tag', 'long-comment', 'many-entries'):
        with zipfile.ZipFile(out / (kind+'.epub'), 'w') as book:
            data = manifest
            if kind == 'stored':
                data = data.replace(b'Method="8"', b'Method="0"')
            if kind == 'split-tag':
                data = data.replace(b'<EncryptedData ', b'<EncryptedData ' + b' ' * 9000)
            if kind == 'many-entries':
                # Cross the small-index threshold and grow every manifest vector.
                start = data.index(b'<EncryptedData ')
                end = data.index(b'</encryption>')
                item = data[start:end].replace(b'Method="8"', b'Method="0"')
                names = [f'OPS/extra-{index}.bin' for index in range(257)]
                for name in names[:24]:
                    book.writestr(name, encrypted)
                extra = b''.join(item.replace(b'OPS/chapter.xhtml', n.encode()) for n in names)
                data = data[:end] + extra + data[end:]
            if kind == 'long-comment':
                book.comment = b'c' * 8192
            book.writestr('META-INF/encryption.xml', data)
            book.writestr('OPS/chapter.xhtml', encrypted * 40 if kind == 'stored' else encrypted)
    # A real v11 metadata cache with one usable spine row; verified by ReaderBook::load.
    text = lambda value: struct.pack('<I', len(value)) + value
    header = b''.join(text(value) for value in (b'Cached protected book', b'Test', b'en'))
    row = text(b'OPS/chapter.xhtml') + struct.pack('<Ih', len(CHAPTER), -1)
    def book_cache(cover):
        metadata = header + text(cover) + text(b'')
        lut = 9 + len(metadata)
        return b'\x0b' + struct.pack('<IHH', lut, 1, 0) + metadata + struct.pack('<I', lut + 4) + row, lut
    cache, lut = book_cache(b'')
    for kind in ('protected', 'plain-spine', 'plain'):
        directory = out / (kind + '.epub.cache')
        directory.mkdir(exist_ok=True)
        (directory/'book.bin').write_bytes(cache)
    # The decoder is a failure stub. Reuse the known encrypted payload to
    # check the bytes delivered for each attempt on a cached, protected cover.
    for name, member in [('covered.epub', 'OPS/cover.jpg'), ('png.epub', 'OPS/cover.png'),
                         ('gif.epub', 'OPS/cover.gif')]:
        with zipfile.ZipFile(out / name, 'w') as book:
            book.writestr('META-INF/container.xml', CONTAINER)
            book.writestr('OPS/package.opf', OPF)
            book.writestr('OPS/chapter.xhtml', CHAPTER)
            book.writestr(member, encrypted)
            book.writestr('META-INF/encryption.xml', manifest.replace(b'OPS/chapter.xhtml', member.encode()))
        directory = out / (name + '.cache')
        directory.mkdir(exist_ok=True)
        covered, _ = book_cache(member.encode())
        (directory / 'book.bin').write_bytes(covered)
    # Home reads records sequentially. A damaged LUT alone does not invalidate its cover.
    for suffix, content in [('bad-lut', cache[:lut] + bytes(4) + row), ('tail', cache + b'x')]:
        directory = out / ('protected.epub.' + suffix)
        directory.mkdir(exist_ok=True)
        (directory/'book.bin').write_bytes(content)
    (out/'truncated.epub').write_bytes((out/'protected.epub').read_bytes()[:-22])
    # A TXT with an empty cover href still reuses an existing sleep BMP.
    text_cache = out / 'sleep.txt.cache'
    text_cache.mkdir(exist_ok=True)
    (text_cache / 'book.bin').write_bytes(cache)
    (out / 'sleep.txt').write_bytes(b'T' * len(CHAPTER))
    (out/'sample.txt').write_bytes(b'A plain text book still takes the protection probe.\n')
    (out/'chapter.xhtml').write_bytes(CHAPTER)

if __name__ == '__main__':
    p=argparse.ArgumentParser();p.add_argument('directory',type=Path);generate(p.parse_args().directory)
