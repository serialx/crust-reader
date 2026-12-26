"""Compare the protected name index with the pinned SDK, independent of entry lookup."""
import ctypes
from pathlib import Path
import re
import runpy
import struct
import subprocess
import tempfile
import zipfile

from generate import generate

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SDK = ROOT / 'freeink-sdk/libs/book/ContentProtection/include'


def manifest_names(directory):
    generate(directory)
    ui = runpy.run_path(str(ROOT / 'test/ui_screens/fixtures.py'))
    book = directory / 'ui.epub'
    ui['epub'](book)
    ui['edit_epub'](book, ui['protect'])
    for book in sorted(directory.glob('*.epub')):
        # This copy lacks the directory end. Its entries are in protected.epub.
        if book.name == 'truncated.epub':
            continue
        with zipfile.ZipFile(book) as archive:
            for name in archive.namelist():
                yield name.encode()
            if 'META-INF/encryption.xml' in archive.namelist():
                yield from references(archive.read('META-INF/encryption.xml'))
    yield from references((ROOT / 'test/content_opf_parser/EncryptionManifestProbeTest.cpp').read_bytes())


def references(data):
    # Keep the literal URI bytes, including the deliberately malformed fixtures.
    return re.findall(rb'CipherReference\b[^>]*?\bURI="([^"]*)"', data)


def compare(names, expected, actual):
    for name, old, new in zip(names, expected, actual, strict=True):
        if old != new:
            raise AssertionError(f'{name[:64]!r} ({len(name)} bytes): SDK {old}, Rust {new}')


def check(directory):
    library = directory / 'reference.so'
    source = b"""
#include <Util.h>
extern "C" uint64_t reference(const char* name, size_t length) {
  return freeink::content::fnv1a64(name, length);
}
"""
    subprocess.run(['c++', '-std=c++20', '-shared', '-fPIC', '-I', SDK, '-x', 'c++', '-',
                    '-o', library], input=source, check=True)
    sdk = ctypes.CDLL(str(library)).reference
    sdk.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
    sdk.restype = ctypes.c_uint64
    names = [b'', b'OPS/a\0b', b'\0', b'\x80\xff\xc3\xa9', bytes(range(256))]
    names.extend(b'x' * (n - 1) + b'Z' for n in (511, 512, 513, 8192, 65535, 65536))
    public = list(manifest_names(directory / 'public'))
    assert {b'OPS/extra-256.bin', b'OPS/aux.bin', b'one.xhtml', b'OEBPS/Fonts/font00372.otf'} <= set(public)
    names.extend(public)
    reference = [sdk(name, len(name)) for name in names]
    binary = directory / 'compare'
    subprocess.run(['rustc', '--edition=2021', '-C', 'overflow-checks=yes', HERE / 'name_hash.rs',
                    '-o', binary], check=True)
    records = b''.join(struct.pack('<I', len(name)) + name for name in names)
    values = list(map(int, subprocess.check_output([binary], input=records).splitlines()))
    compare(names, reference, values)
    # Wrong ZIP basis on the empty name and a C-string length on a counted name.
    for index, wrong in [(0, 14695981039346656037), (1, sdk(names[1], names[1].index(0)))]:
        broken = values.copy()
        broken[index] = wrong
        try:
            compare(names, reference, broken)
        except AssertionError:
            continue
        raise AssertionError(f'accepted planted fault at {index}')
    print(f'{len(names)} names including {len(public)} public entries and references, both faults rejected')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as temp:
        check(Path(temp))
