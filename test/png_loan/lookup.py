"""Compare the ten-bit reference to the production lookup on public ZIP, PNG and mutation inputs."""
from collections import Counter
import io
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
TEST = HERE.parent
RUST = TEST.parent / 'rust'
sys.path[:0] = [str(TEST / 'inflate_stream'), str(TEST / 'ui_screens')]
import fixtures
import test_mutations


def build(tmp):
    result = subprocess.check_output(
        ['cargo', 'build', '--offline', '--locked', '-p', 'xp-core', '--message-format=json'],
        cwd=RUST, text=True)
    adler = next(Path(f) for a in map(json.loads, result.splitlines())
                 if a['reason'] == 'compiler-artifact' and a['target']['name'] == 'adler2'
                 for f in a['filenames'] if f.endswith('.rlib'))
    rustc = ['rustc', '--edition=2021', '-O', '-L', f'dependency={adler.parent}']
    options = []
    for name in ('old', 'new'):
        src = RUST / 'crates/xp-core/src/inflate/miniz/src'
        if name == 'old':
            src = Path(shutil.copytree(src, tmp / 'reference'))
            path = src / 'inflate/core.rs'
            text = path.read_text()
            key = 'const FAST_LOOKUP_BITS: u8 = 8;'
            if text.count(key) != 1:
                raise ValueError('Review the fast lookup width')
            path.write_text(text.replace(key, 'const FAST_LOOKUP_BITS: u8 = 10;'))
        lib = tmp / f'lib{name}.rlib'
        subprocess.run(rustc + ['--crate-type=rlib', '--crate-name', name, '--extern', f'adler2={adler}',
                                src / 'lib.rs', '-o', lib], cwd=RUST, check=True)
        options += ['--extern', f'{name}={lib}']
    subprocess.run(rustc + options + [HERE / 'lookup.rs', '-o', tmp / 'lookup'], cwd=RUST, check=True)


def streams(data):
    if data.startswith(b'\x89PNG\r\n\x1a\n'):
        at, parts = 8, []
        while at + 12 <= len(data):
            count, kind = struct.unpack_from('>I4s', data, at)
            if kind == b'IDAT':
                parts.append(data[at + 8:at + 8 + count])
            at += 12 + count
        yield 'png', 1, b''.join(parts)
    elif zipfile.is_zipfile(io.BytesIO(data)):
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for info in archive.infolist():
                at = info.header_offset
                start = at + 30 + sum(struct.unpack_from('<HH', data, at + 26))
                if info.compress_type == zipfile.ZIP_DEFLATED:
                    yield 'zip', 0, data[start:start + info.compress_size]
                if info.filename.lower().endswith('.png'):
                    yield from streams(archive.read(info))


def corpus(tmp):
    names = subprocess.check_output(['git', 'ls-files', '-z', 'test'], cwd=TEST.parent).decode().split('\0')
    for name in names:
        if name.lower().endswith(('.zip', '.epub', '.png')):
            yield from streams((TEST.parent / name).read_bytes())
    with tarfile.open(TEST / 'image_golden/corpus.tar.gz') as archive:
        for item in archive:
            if item.name.lower().endswith('.png'):
                yield from streams(archive.extractfile(item).read())
    for kind, w, h in [('rgba', 528, 792), ('rgb', 173, 99), ('gray1', 65, 93)]:
        path = tmp / 'overlay.png'
        fixtures.overlay_png(path, kind, w, h)
        yield from streams(path.read_bytes())
    for path in sorted((TEST / 'inflate_stream/fixtures').iterdir()):
        if path.suffix in ('.raw', '.zlib'):
            yield 'golden', int(path.suffix == '.zlib'), path.read_bytes()


def main(tmp):
    build(tmp)
    counts = Counter()
    data = bytearray()
    for group, wrapper, payload in corpus(tmp):
        counts[group] += 1
        for step, limit in [(1, 7), (512, 2048), (4096, 32768)]:
            data += struct.pack('<4I', wrapper, step, limit, len(payload)) + payload
    for wrapper, step, limit, payload in test_mutations.corpus():
        counts['mutations'] += 1
        data += struct.pack('<4I', wrapper, step, limit, len(payload)) + payload
    print(counts, flush=True)
    if not all(counts[g] for g in ('zip', 'png', 'golden', 'mutations')):
        raise ValueError('Empty input group')
    subprocess.run([tmp / 'lookup'], input=data, check=True, timeout=90)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        main(Path(folder))
