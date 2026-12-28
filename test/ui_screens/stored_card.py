"""Stock FAT32 seeds and the exact file inventory retained after each guest run."""
import hashlib
import json
import re
import subprocess

from lane_kit.B.E.fat35 import files35, image_files

MTIME = bytes.fromhex('00002158')  # FAT local midnight 2024-01-01, like sync_lane.book_card.
VOCAB = '/vocabulary.jsonl'
CLIP = '/.crosspoint/clippings/epub_3902228356.bin'
COPIES = {VOCAB: 'vocabulary.jsonl', CLIP: 'clipping.bin'}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inventory(entries, save=None):
    files = {}
    for path, data, _ in entries:
        if path in files:
            raise ValueError(f'Duplicate card file {path}')
        files[path] = digest(data)
        if save and path in COPIES:
            (save / COPIES[path]).write_bytes(data)
    return files


def seed(cli, image, puts):
    # --put stamps the destination at copy time. Set the FAT times after the
    # last copy and before boot, retaining the file hashes for contracts.py.
    subprocess.run([cli, 'sd', 'new', image], check=True, stdout=subprocess.DEVNULL)
    for path, target in puts:
        subprocess.run([cli, 'sd', 'put', image, path, '--to', target], check=True, stdout=subprocess.DEVNULL)
    files = inventory(image_files(image, seed_mtime=MTIME))
    for path in files:
        print(image.parent.name, path, 'normalized seed FAT mtime to 2024-01-01')
    return files


def record(case):
    return inventory(files35(case), case)


# screenshot.rs emits a generic name or repeats the title in a subdirectory.
SCREENSHOT = re.compile(
    r'(/screenshots/(?:screenshot-|([^/]+)/\2(?:_ch[0-9]+)?_p[0-9]+_[0-9]+pct_))(0|[1-9][0-9]*)\.bmp')


def split_screenshots(name, files):
    """Keep the prefix, order, count and full digest, even for identical pictures."""
    pictures, others = [], {}
    for path, checksum in files.items():
        match = SCREENSHOT.fullmatch(path)
        if match and int(match[3]) <= 0xffffffff:
            print(name, path, 'normalized screenshot uptime')
            pictures.append((int(match[3]), match[1], checksum))
        else:
            others[path] = checksum
    return others, [(prefix, checksum) for _, prefix, checksum in sorted(pictures)]


def vocabulary(name, raw, latest):
    from session_clock import RTC, mask
    lines = raw.decode().splitlines(keepends=True)
    if not lines:
        raise ValueError('Empty vocabulary')
    for i, line in enumerate(lines):
        if i == 0 and len(lines) > 1 and line == '{"word":"previous"}\n':  # vocabulary-append seed
            continue
        item = json.loads(line)
        ident, stamp = item.get('id'), item.get('timestamp')
        if not isinstance(ident, str) or not re.fullmatch('[0-9a-f]{32}', ident):
            raise ValueError('Invalid vocabulary ID')
        if type(stamp) is not int or not RTC <= stamp <= latest:
            raise ValueError('Invalid vocabulary timestamp')
        lines[i] = mask(mask(line, 'id', ident), 'timestamp', stamp)
        print(name, VOCAB, 'normalized id and timestamp on line', i + 1)
    return ''.join(lines).encode()


def clipping(name, raw, latest):
    from session_clock import RTC
    # v4, one Oracle.epub row: three length-prefixed strings, then eight u16s.
    offset = 3
    for _ in range(3):
        offset += 4 + int.from_bytes(raw[offset:offset + 4], 'little')
    if (raw[:3] != b'\x04\x01\x00' or offset != 51 or len(raw) < 125
            or not RTC <= int.from_bytes(raw[67:71], 'little') <= latest):
        raise ValueError('Invalid clipping record or timestamp')
    print(name, CLIP, 'normalized timestamp [67,71)')
    return raw[:67] + bytes(4) + raw[71:]


def compared(case, run):
    from session_clock import RTC
    name = run['name']
    if not run.get('card_files'):
        raise ValueError(f'{name}: missing card inventory')
    files = run['card_files'].copy()
    # Receipts drop the sparse image after capture. Keep the original hashes
    # and verify the saved bytes before applying any field rule.
    if (case / 'run/card.img').exists() and inventory(files35(case)) != files:
        raise ValueError(f'{name}: missing or changed card inventory')
    # clipping-journal starts with a synced row and clipping-detail deletes
    # its row. Neither is the single freshly saved record described above.
    group = run['group']
    if group in ('clippings', 'panel-uc8279d-clippings'):
        path, normalize = CLIP, clipping
    elif group in ('vocabulary-append', 'vocabulary-history', 'vocabulary-html'):
        path, normalize = VOCAB, vocabulary
    else:
        return split_screenshots(name, files)
    if path not in files:
        raise ValueError(f'{name}: missing {path}')
    raw = (case / COPIES[path]).read_bytes()
    if digest(raw) != files[path]:
        raise ValueError(f'{name}: changed copy of {path}')
    rows = (json.loads(line) for line in (case / 'run/run.jsonl').read_bytes().splitlines())
    latest = RTC + max(row.get('guest_ms', 0) for row in rows) // 1000
    files[path] = digest(normalize(name, raw, latest))
    return split_screenshots(name, files)


def compare(old, left, new, right):
    from contracts import case_directory
    before, old_pictures = compared(case_directory(old, left), left)
    after, new_pictures = compared(case_directory(new, right), right)
    paths = sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))
    if old_pictures != new_pictures:
        paths.append('/screenshots/')
    if paths:
        raise ValueError(f'Stored files differ: {right["name"]} {paths}')
