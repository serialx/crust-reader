#!/usr/bin/env python3
"""Offline Transparent X3 cases. See README for public Korean inputs and replay."""
import argparse
import gzip
import hashlib
import html
import json
from pathlib import Path
import random
import re
import shutil
import subprocess
import sys
import zipfile

HERE = Path(__file__).resolve().parent
TEST = HERE.parent
sys.path.insert(0, str(TEST / 'ui_screens'))
import fixtures

CASES = json.loads((HERE / 'transparent.json').read_text())
PAGE_ERROR = 'the page behind it is not available'
FONT = 'a414da98dd603a5b9bccdd9e47578bcf93f8015f95ef1df59ae0be291d00732a'
PICTURE = '<p><img src="images/jpeg_format.jpg" alt="test" width="240"/></p>'
WORDS = ('before morning across the river bright stones dawn high clouds green sunlight falling near coast '
         'crickets warmer summer narrow path winds water blowing hillside beneath is cool breeze light little '
         'eyes and far over with shore trees walk then paper sleep quiet').split()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def story(path):
    body = path.read_text().split('<div class="mw-content-ltr mw-parser-output"')[1].split('<div class="noprint"')[0]
    paragraphs = [html.unescape(re.sub('<[^>]+>', '', s)).strip() for s in re.findall('<p>(.*?)</p>', body, re.S)]
    text = ''.join('<p>' + html.escape(s) + '</p>' for s in paragraphs)
    if digest(text.encode()) != '9ca1b65d7412ad24ebb58d43bf70761621d567df52a1367f84b3196f747d4fda':
        raise ValueError('Unexpected Korean text')
    return text


def chapter(volume, page, rng, rich, korean):
    if korean:
        return '<h2>운수 좋은 날</h2>' + korean * 4 + PICTURE
    heading = f'<h2>Volume {volume} Chapter {page}</h2>'
    if rich and volume == page == 1:
        letters = ' '.join(''.join(map(chr, range(i, i + 7))) for i in range(192, 590, 7))
        heading += f'<p>{letters}<b>{letters}</b> <em>{letters}</em></p>'
    lines = [f'<p>{i}. ' + ' '.join(rng.choices(WORDS, k=49)) + ' <em>By the sea.</em></p>' for i in range(1, 156)]
    return heading + lines[0] + PICTURE + ''.join(lines[1:]) + ('' if rich else ''.join(lines))


def book(path, volume, rich, korean):
    rng = random.Random(volume)
    with zipfile.ZipFile(TEST / 'epubs/test_jpeg_images.epub') as base, zipfile.ZipFile(path, 'w') as out:
        def put(name, data, stored=False):
            method = zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED
            out.writestr(zipfile.ZipInfo(name), data, compress_type=method)

        for name in base.namelist():
            if 'chapter' in name:
                continue
            data = base.read(name)
            if name.endswith('.opf'):
                meta = data.decode().replace('</metadata>', '<meta name="cover" content="cover"/></metadata>')
                meta = meta.replace('<manifest>', '<manifest><item id="cover" href="cover.jpg" media-type="image/jpeg"/>'
                                     '<item id="css" href="style.css" media-type="text/css"/>')
                if korean:
                    meta = re.sub('(<dc:title>).*?(</dc:title>)', rf'\g<1>운수 좋은 날 {volume}\g<2>', meta)
                data = meta.encode()
            put(name, data, name == 'mimetype')
        cover = ('scaling_test', 'gradient_test', 'grayscale_test')[volume - 1] if korean else 'scaling_test'
        put('OEBPS/cover.jpg', base.read(f'OEBPS/images/{cover}.jpg'))
        put('OEBPS/style.css', 'p {text-indent: 1em; margin:0.15em 0; text-align:justify;} '
                                'h2 {text-align:center} em{font-style:italic}')
        for page in range(1, 11):
            body = chapter(volume, page, rng, rich, korean)
            put(f'OEBPS/chapter{page}.xhtml', '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter</title>'
                '<link rel="stylesheet" href="style.css" type="text/css"/></head><body>' + body + '</body></html>')
        if not rich:
            put('OEBPS/images/extra.jpg', base.read('OEBPS/images/scaling_test.jpg'), True)
            for i in range(4):
                put(f'OEBPS/images/art{i}.jpg', base.read('OEBPS/images/wide_scaling_test.jpg'), True)


def prepare(root, case, source):
    korean = case.startswith('ko')
    rich = case == 'r55'
    family = 'Dalbit' if korean else 'NotoSans'
    size = 14 if rich else 16
    fonts = root / family
    fonts.mkdir()
    if korean:
        font = source / 'Dalbit/Dalbit_16.cpfont'
        if digest(font.read_bytes()) != FONT:
            raise ValueError('Unexpected Korean font')
        shutil.copy(font, fonts)
        names = ['Story1', 'Story2', 'Story3']
        text = story(source / 'story.html')
    else:
        with gzip.open(TEST / 'text_golden/fonts/NotoSans_14.cpfont.gz') as stream:
            font = stream.read()
        for pt in (8, 10, 12, size):
            (fonts / f'NotoSans_{pt}.cpfont').write_bytes(font)
        names = ['rich', 'Volume2', 'Volume3', 'Volume4', 'Volume5'] if rich else ['Coast']
        text = ''
    settings = dict(language='EN', fontFamily=1, fontSize=16, sdFontFamilyName=family, sleepTimeoutMinutes=30,
                    frontButtonFollowOrientation=0, textAntiAliasing=1, readerMenuStyle=0, orientation=0,
                    screenInverted=0, uiTheme=2 if case == 'koThree' else 1, sleepScreen=7, fontPointSize=size)
    if not rich:
        settings.update(statusBarTitle=1, statusBarChapterPageCount=1, statusBarBookProgressPercentage=1, statusBarBattery=1)
    books = []
    for i, name in enumerate(names, 1):
        book(root / (name + '.epub'), i, rich, text)
        books.append(dict(title=('운수 좋은 날 ' if korean else 'Along the coast, volume ') + str(i),
                          path=f'/{name}.epub', author='현진건' if korean else 'Public fixture',
                          coverBmpPath=f'/.crosspoint/missing_epub_{i-1}/thumb_[HEIGHT].bmp' if korean else ''))
    (root / 'settings.json').write_text(json.dumps(settings))
    (root / 'recent.json').write_text(json.dumps(dict(books=books)))
    (root / 'state.json').write_text('{"showBootScreen":true}')
    fixtures.overlay_png(root / 'sleep-overlay.png', 'rgba', 528, 792)
    return [root / (name + '.epub') for name in names], fonts


def steps(case):
    script = ['ready', 'wait:5', 'wait-quiet:2', 'shot:home']
    if case == 'gs':
        script.extend(['press:up:150', 'wait:2', 'wait-quiet:1', 'press:confirm:150', 'wait:4', 'wait-quiet:1'])
    if case in ('gr', 'koReader', 'r55'):
        script.extend(['press:confirm:150', 'wait:18', 'wait-quiet:1', 'shot:first'])
        if case != 'r55':
            script.extend(['press:right:150', 'wait:8', 'wait-quiet:1'])
    return script + ['shot:before', 'heap:entry', 'mark:sleep', 'press:power:1600', 'wait:10', 'wait-quiet:1',
                     'shot:sleep', 'mark:end', 'heap:end']


def check(root, case):
    from PIL import Image
    expected = CASES[case]
    for frame in ('before', 'sleep'):
        with Image.open(root / 'run/shots' / (frame + '.png')) as image:
            value = digest(image.convert('L').tobytes())
            if image.size != (528, 792) or value != expected[frame]:
                raise ValueError(f'{case}: unexpected {frame} frame {value}')
    log = (root / 'run/log.txt').read_text()
    errors = [line for line in log.splitlines() if 'Sleep picture ' in line and ' left out:' in line]
    if 'difference' in expected:
        reason = expected.get('refusal', PAGE_ERROR)
        if len(errors) != 1 or f'Sleep picture /sleep-overlay.png left out: {reason}' not in errors[0]:
            raise ValueError(f'{case}: missing or changed sleep refusal')
    elif errors or expected['sleep'] != expected['crosspoint']:
        raise ValueError(f'{case}: expected the published picture')
    print(case, expected.get('difference', 'equal to CrossPoint 2.1.0'))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('case', choices=CASES)
    parser.add_argument('out', type=Path)
    parser.add_argument('--image', type=Path, help='X3 flash image with bootloader and partition table')
    parser.add_argument('--korean', type=Path)
    parser.add_argument('--identity', type=Path)
    args = parser.parse_args()
    root = args.out.resolve()
    if args.image:
        if not args.identity or (args.case.startswith('ko') and not args.korean):
            parser.error('provide --identity and, for koReader or koThree, --korean')
        identity = json.loads(args.identity.read_text())
        cli = identity['cli']
        root.mkdir(parents=True)
        books, fonts = prepare(root, args.case, args.korean)
        card = root / 'card.img'
        for op, files in [('new', []), ('put', [root / 'sleep-overlay.png', *books]),
                          ('put', [root / 'settings.json', root / 'recent.json', root / 'state.json', '--to', '/.crosspoint']),
                          ('put', [fonts, '--to', '/.fonts'])]:
            subprocess.run([cli, 'sd', op, card, *files], check=True)
        subprocess.run([cli, 'run', args.image.resolve(), '--sd', card, '--machine', 'x3', '--qemu',
                        Path(identity['qemu']).parent, '--sleep', 'off', '--timeout', '90', '--out', root / 'run',
                        *steps(args.case)], check=True)
        card.unlink()
    check(root, args.case)


if __name__ == '__main__':
    main()
