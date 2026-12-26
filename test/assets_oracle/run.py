#!/usr/bin/env python3
"""Replay production asset output against pre-port hashes, including short writes."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent

def screenshot(w, h, orientation):
    # Project panel pixels forward. The production implementation reads backward from the BMP.
    width, height = (h, w) if orientation % 2 == 0 else (w, h)
    stride = (width + 31) // 32 * 4
    pixels = bytearray(stride * height)
    for y in range(h):
        for x in range(w):
            i = (y * w + x) // 8
            if ((i * 73 + (i >> 5) * 19) ^ 0xa5) & (128 >> (x % 8)):
                col, row = [(h - 1 - y, w - 1 - x), (w - 1 - x, y), (y, x), (x, h - 1 - y)][orientation]
                pixels[row * stride + col // 8] |= 128 >> (col % 8)
    return struct.pack("<2s6I2H8I", b"BM", len(pixels)+62, 0, 62, 40, width, height,
                       1, 1, 0, len(pixels), 2835, 2835, 2, 2, 0, 0xffffff) + pixels

def promoted_rectangles(binary, text, version, bounds):
    # Derive the new trace from the frozen C encoder at an explicit version.
    bitmap = subprocess.run([binary.with_name('qr_bitmap'), 'raw', str(version)],
                            input=text.encode(), capture_output=True, check=True).stdout
    x, y, w, h = bounds
    n = 4 * version + 17
    scale = max(1, min(w, h) // n)
    x += int((w - n * scale) / 2)
    y += int((h - n * scale) / 2)
    return ''.join(f'{x + i % n * scale},{y + i // n * scale},{scale},{scale},1,'
                   for i in range(n * n) if bitmap[i // 8] & (128 >> (i % 8))).encode()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('binary', type=Path)
    parser.add_argument('--capture', action='store_true')
    args = parser.parse_args()
    binary = args.binary.resolve()
    results = {}
    checked_prefixes = set()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with tarfile.open(HERE.parent / 'image_golden/corpus.tar.gz') as archive:
            archive.extractall(root, filter='data')
        inputs = sorted(root.glob('*.jpg'))
        for source in inputs[:]:
            if '37x29' not in source.name:
                continue
            data = source.read_bytes()
            for length in [0, 2, 20, len(data)//2, len(data)-2]:
                path = root / f'{source.stem}-truncated-{length}.jpg'
                path.write_bytes(data[:length])
                inputs.append(path)
        def run(key, *argv):
            value = subprocess.run([str(binary), *map(str, argv)], capture_output=True,
                                   env={**os.environ, 'IMAGE_DIAGNOSTIC_LOGS': '1'}, timeout=20)
            if value.returncode:
                raise RuntimeError((key, value.returncode, value.stderr.decode(errors='replace')))
            if key.startswith("screenshot/"):
                _, w, h, orientation = key.split("/")
                expected = screenshot(int(w), int(h), int(orientation))
                if value.stdout != b"\x01" + expected:
                    raise RuntimeError(f"{key} differs from the upstream BMP layout")
                if int(orientation) != 0 or int(h) > 544:
                    return
                key = key.rsplit("/", 1)[0]
            if key.startswith("jpeg/") and argv[-1] != 2**64-1:
                if len(full) - 1 > argv[-1]:
                    if value.stdout != b"\0" + full[1:1 + argv[-1]]:
                        raise RuntimeError(f"{key} did not fail at the short write")
                    checked_prefixes.add(key)
                    return
            results[key] = {'bytes':len(value.stdout), 'sha256':hashlib.sha256(value.stdout).hexdigest(),
                            'logs':value.stderr.decode(errors='replace')}
            return value.stdout
        for source in inputs:
            for variant in range(10):
                for limit in [2**64-1, 0, 17, 70]:
                    data = run(f'jpeg/{source.name}/{variant}/{limit}', 'jpeg', source, variant, limit)
                    if limit == 2**64-1:
                        full = data
        for w,h in [(792,528),(800,480),(768,552),(8,1),(16,9),(24,31)]:
            for orientation in range(4):
                run(f'screenshot/{w}/{h}/{orientation}', 'screenshot', root/'screenshot.bmp',w,h,orientation)
        for i,text in enumerate(['', 'https://crosspointreader.com', 'WIFI:T:WPA;S:Reader;P:hello;;',
                                 '한글 UTF-8 日本語', *['x'*n for n in [114,115,395,396,1066,1067,2110,2111,2953,2954]],
                                 'x'*2952+'한글']):
            path = root/'qr.txt'
            path.write_text(text)
            for bounds in [(3,7,200,240),(0,0,1,1),(-7,13,527,792)]:
                key = f'qr/{i}/{bounds}'
                trace = run(key, 'qr', path, *bounds)
                version = {114: 10, 395: 20, 1066: 30, 2110: 40}.get(len(text))
                if version and not args.capture:
                    assert trace == promoted_rectangles(binary, text, version, bounds), key
                    checked_prefixes.add(key)
                    del results[key]
    golden = HERE/'goldens.json.gz'
    if args.capture:
        with gzip.open(golden,'wt') as stream:
            json.dump(results,stream,sort_keys=True)
    else:
        with gzip.open(golden,'rt') as stream:
            expected=json.load(stream)
        expected.pop("screenshot/768/552", None)
        for key in checked_prefixes:
            expected.pop(key, None)
        errors=[key for key in sorted(expected.keys()|results.keys()) if expected.get(key)!=results.get(key)]
        if errors:
            for key in errors[:20]:
                print(key, '\nold:',expected.get(key),'\nnew:',results.get(key))
            raise SystemExit(f'{len(errors)} differing cases')
    print(f'{len(results)} asset cases passed')

if __name__ == '__main__':
    main()
