"""Compare the displayed source with a firmware screenshot and report gray changes separately."""
import argparse
import hashlib
import json
from pathlib import Path

from PIL import Image, ImageChops

import capture


def picture(path):
    with Image.open(path) as image:
        return image.convert('L')


def outside_art(image):
    # Fixture rectangle of the transparent sleep picture in the X3 viewer controls.
    mask = image.point(lambda v: 255 if v >= 128 else 0)
    mask.paste(255, (216, 332, 312, 460))
    return mask.histogram()[0]


def inspect(root):
    result = json.loads((root / 'result.json').read_bytes())
    case = root / result['case']
    run = case / 'run'
    frames = [(e['name'], run / e['file']) for e in capture.records(run / 'run.jsonl') if e.get('step') == 'shot']
    shots = dict(frames)
    if not shots or len(shots) != len(frames):
        raise ValueError('missing or duplicate pictures')
    checks = result['checks']
    report = dict(case=result['case'], false_checks=sorted(k for k, v in checks.items() if not v))
    if 'viewer' in root.name:
        before, after = outside_art(picture(frames[0][1])), outside_art(picture(shots['sleep']))
        report.update(outside_before=before, outside_sleep=after)
        if not before or after:
            raise ValueError('expected viewer clear before sleep')
        if 'viewer-direct' in root.name:
            return report
    if 'restored' not in shots or frames[0][0] == 'restored':
        raise ValueError('missing before or restored frame')
    index = list(shots).index('restored')
    before, restored = [path for _, path in frames[index-1:index+1]]
    bmp, = case.glob('*.bmp')
    if checks.get('bmp') != capture.sha(bmp):
        raise ValueError('changed or missing screenshot digest')
    if not any(all(capture.same_picture(bmp, path, o) for path in (before, restored)) for o in (0, 3)):
        raise ValueError('one-bit screenshot mismatch')
    a, b = picture(before), picture(restored)
    diff = ImageChops.difference(a, b)
    report.update(one_bit=True, gray_pixels=sum(diff.histogram()[1:]),
                  before=hashlib.sha256(a.tobytes()).hexdigest(), restored=hashlib.sha256(b.tobytes()).hexdigest())
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('parent', type=Path, help='parent runs directory')
    parser.add_argument('candidate', type=Path, help='candidate runs directory')
    parser.add_argument('cases', nargs='+', help='e.g. display75/viewer-0')
    args = parser.parse_args()
    failed = False
    for name in args.cases:
        key = name.replace('/', '+')
        try:
            a, b = (inspect(folder / key) for folder in (args.parent, args.candidate))
            print(name, json.dumps(dict(parent=a, candidate=b)))
            if a != b:
                raise ValueError('display evidence differs between readings')
        except (KeyError, OSError, ValueError) as error:
            print(f'{name}: review required ({error})')
            failed = True
    return int(failed)


if __name__ == '__main__':
    raise SystemExit(main())
