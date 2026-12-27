#!/usr/bin/env python3
"""Run python3 test/png_loan/overlay.py to compare the file prototype with the dense sleep painter."""
from pathlib import Path
import subprocess
import tempfile

from compare import HERE, RUST, fixtures, host_rustc


def backgrounds(width, height):
    size = width * height // 8
    yield 'black', bytes(size)
    yield 'white', bytes([255]) * size
    # A small repeated bitmap of the word INK, with asymmetric padding.
    letters = (b'\x70\x88\x88', b'\x20\xc8\x90', b'\x20\xa8\xe0',
               b'\x20\x98\x90', b'\x70\x88\x88')
    page = bytearray([255]) * size
    for y in range(9, height - 18, 17):
        for dy, line in enumerate(letters):
            for x in range(3, width // 8 - 6, 5):
                start = (y + dy) * (width // 8) + x
                page[start:start + 3] = bytes(255 - byte for byte in line)
    yield 'text', page


def run(tmp):
    rustc, libs, env = host_rustc()
    for source, name, flags in [('retry.rs', 'dense', ['--cfg', 'feature="display-uc8253"']),
                                ('probe.rs', 'candidate', ['--cfg', 'overlay_file'])]:
        subprocess.run(rustc + flags + ['--extern', f'xp_ui={libs["xp_ui"]}',
                       '--extern', f'xp_core={libs["xp_core"]}', HERE / source, '-o', tmp / name],
                       cwd=RUST, env=env, check=True)
    n = 0
    for w, h in [(528, 792), (480, 800), (73, 39), (925, 463)]:
        for kind in fixtures.PNG_KINDS:
            png = tmp / 'overlay.png'
            fixtures.overlay_png(png, kind, w, h)
            for width, height in [(792, 528), (800, 480)]:
                for bg, pixels in backgrounds(width, height):
                    (tmp / bg).write_bytes(pixels)
                for orientation in range(4):
                    mode = 'crop' if w == 925 or (w == 480 and orientation % 2) else 'fit'
                    params = [str(width), str(height), str(orientation), mode]
                    for bg in ('black', 'white', 'text'):
                        subprocess.run([tmp / 'dense', png.name, bg, '0', *params], cwd=tmp, check=True)
                        (tmp / 'dense.raw').replace(tmp / f'{bg}.dense')
                    passes = (2, 4, 8)[n % 3]
                    subprocess.run([tmp / 'candidate', png.name, *params, str(passes)],
                                   cwd=tmp, check=True, stdout=subprocess.DEVNULL)
                    n += 1
            print(f'{kind} {w}x{h} matched on X3 and X4, all four orientations', flush=True)
    print(f'{n} files, {3*n} pages, {21*n} plane comparisons')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory))
