"""Regenerate the Dalbit subsets from the OFL Nanum Gothic Regular font.

Run python3 test/ui_screens/daily_font.py /path/to/NanumGothic-Regular.ttf
with the dependencies of lib/EpdFont/scripts/fontconvert_sdcard.py.
Source https://github.com/google/fonts/tree/main/ofl/nanumgothic
License and reserved font names in fonts/Dalbit/OFL.txt.
"""
import gzip
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile

DEST = Path(__file__).resolve().parent / 'fonts/Dalbit'
CONVERT = DEST.parents[3] / 'lib/EpdFont/scripts/fontconvert_sdcard.py'


def generate(font):
    if hashlib.sha256(font.read_bytes()).hexdigest() != '76f45ef4a6bcff344c837c95a7dcc26e017e38b5846d5ae0cdcb5b86be2e2d31':
        raise ValueError('Unexpected Nanum Gothic input')
    text = (DEST / 'page.txt').read_text() + '운수 좋은 날현진건…'
    ranges = ['(0x20-0x7e)'] + [f'(0x{n:x}-0x{n:x})' for n in sorted(set(map(ord, text))) if n > 126]
    with tempfile.TemporaryDirectory() as work:
        for size in (8, 10, 12, 14, 16):
            path = Path(work) / f'Dalbit_{size}.cpfont'
            subprocess.run([sys.executable, '-B', CONVERT, '--intervals', ','.join(ranges), '--size', str(size),
                            '--style', 'regular', font, '-o', path], check=True)
            (DEST / (path.name + '.gz')).write_bytes(gzip.compress(path.read_bytes(), mtime=0))


if __name__ == '__main__':
    generate(Path(sys.argv[1]))
