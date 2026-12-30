"""Batch-only proofs for repeated stock placements and the X3 clipping export."""
import argparse
from collections import Counter
from datetime import datetime, timezone
import json
from pathlib import Path
import re

import capture
import compare
import guard_pair
import network_heap as heap
from session_clock import RTC
import stored_card as card


def panel(directory):
    frames, _, count = guard_pair.wire(directory / 'wire', 0x12 if directory.name.startswith('x3-') else 0x20)
    log = (directory / 'run/log.txt').read_text(errors='replace')
    return frames, count, re.findall(r'\[EPD\] (display[A-Za-z]+ mode=\d+)|(\w+ refresh) \(', log)


def live(directory, mark, free, events):
    data = json.loads((directory / 'run/heaps' / (mark + '.json')).read_bytes())
    if (not data['traced'] or data['missing'] or not 0 < data['traceEvents'] <= len(events)
            or sum(h['infoFree'] for h in data['heaps']) != free):
        raise ValueError(f'{mark}: incomplete trace or heap snapshot')
    blocks = Counter()
    for h in data['heaps']:
        if h['corrupt'] or len(h['blocks']) != 4 * len(h['sites']):
            raise ValueError(f'{mark}: corrupt block list')
        for i, site in enumerate(h['sites']):
            offset, charge, kind, size = h['blocks'][4*i:4*i+4]
            if kind == 2:
                name = data['siteNames'][site]['fn'] if site >= 0 else ''
                blocks[size, name, charge] += 1
    return blocks


def placement(states, parents):
    """A whole candidate reading needs a single parent witness, including all charges."""
    if min(parents, len(states) - parents) < 2:
        raise ValueError('Repeat both sides with traces')
    first, blocks = states[0]
    moves = []
    for index, (values, current) in enumerate(states):
        if len(values) != len(first) or list(current) != list(blocks):
            raise ValueError('Different marks or boots')
        for number, (mark, before) in enumerate(blocks.items()):
            after = current[mark]
            column = 3 * (number - len(blocks))
            delta = sum(charge * count for (_, _, charge), count in (after - before).items())
            delta -= sum(charge * count for (_, _, charge), count in (before - after).items())
            if first[column] - values[column] != delta:
                raise ValueError(f'{mark}: unexplained change in free bytes')
            for a, b in zip(sorted((before - after).elements()), sorted((after - before).elements()), strict=True):
                if a[:2] != b[:2] or not a[1]:
                    raise ValueError(f'{mark}: live request changed or unknown caller')
                moves.append((index, mark, a[0], a[1], a[2], b[2]))
    if not moves or any(max(col) - min(col) > 64 for col in zip(*(v for v, _ in states))):
        raise ValueError('No charge movement or spread above 64 bytes')
    witnesses = []
    for state in states[parents:]:
        if state not in states[:parents]:
            raise ValueError('No parent has this complete state')
        witnesses.append(states.index(state))
    return dict(moves=moves, parent_indexes=witnesses, values=[v for v, _ in states])


def stock(case, roots, parents, parent_elf, candidate_elf):
    if '/' in case or heap.is_network(case):
        raise ValueError('Expected a stock offline case')
    states, log_changes = [], []
    for index, root in enumerate(roots):
        directory = root / case
        if index and (not compare.compare(roots[0], root)['passed'] or panel(directory) != first_panel):
            raise ValueError('Different output')
        if not index:
            first_panel = panel(directory)
        reading = heap.read(directory)
        events = list(heap.allocations((directory / 'run/trace.bin').read_bytes()))
        if index:
            elf = parent_elf if index < parents else candidate_elf
            result = heap.requests(roots[0] / case, directory, parent_elf, elf)
            if result['new']:
                raise ValueError('New request size')
            if result['omitted']:
                log_changes.append((index, result['omitted']))
        blocks = {}
        values = list(reading.peaks)
        for mark, free, minimum, largest in reading.marks:
            if mark in blocks:
                raise ValueError('Duplicate heap mark')
            blocks[mark] = live(directory, mark, free, events)
            values.extend([free, minimum, largest])
        states.append((values, blocks))
    return dict(placement(states, parents), logs=log_changes)


def minute(export, stamp):
    """Only the two ASCII minute digits may move, including a one-second rollover."""
    text = export[109:117]
    if text not in [datetime.fromtimestamp(t, timezone.utc).strftime('%I:%M %p').encode()
                    for t in (stamp, stamp + 1)]:
        raise ValueError('Clipping text disagrees with its binary timestamp')
    return text.decode(), card.digest(export[:112] + bytes(2) + export[114:])


def clipping_files(directory, latest):
    # Match the Oracle.epub FAT entry used by this fixture, including its length.
    with (directory / 'run/card.img').open('rb') as image:
        root = image.read(2 * 1024 * 1024)
    pos = root.index(b'ORACLE~1EPU')
    if pos % 32 or int.from_bytes(root[pos+28:pos+32], 'little') != 1655:
        raise ValueError('Unexpected book entry')
    stamp = int.from_bytes(root[pos+22:pos+26], 'little')
    old = f'/.crosspoint/epub_3902228356_1655_{stamp}/'
    new = '/.crosspoint/epub_3902228356_1655_FATTIME/'
    entries = list(card.files35(directory))
    hashes = card.inventory(entries)
    raw = {name: b for name, b, _ in entries}
    clip = raw[card.CLIP]
    hashes[card.CLIP] = card.digest(card.clipping(directory.name, clip, latest))
    seconds = int.from_bytes(clip[67:71], 'little')
    export = '/My Clippings.txt'
    text, hashes[export] = minute(raw[export], seconds)
    recent = '/.crosspoint/recent.json'
    if old.encode() not in raw[recent]:
        raise ValueError('Book cache time missing from recent list')
    hashes[recent] = card.digest(raw[recent].replace(old.encode(), new.encode()))
    for name in list(hashes):
        if name.startswith('/.crosspoint/epub_'):
            if not name.startswith(old):
                raise ValueError('Unexpected book cache')
            hashes[new + name[len(old):]] = hashes.pop(name)
    return card.split_screenshots(directory.name, hashes), (seconds, text, hashes[export])


def clipping_state(directory):
    events = capture.records(directory / 'run/run.jsonl')
    latest = RTC + max(row.get('guest_ms', 0) for row in events) // 1000
    files, proof = clipping_files(directory, latest)
    shots = [(e['name'], e['pixels_sha256']) for e in events if e.get('step') == 'shot']
    marks = [(e['name'], e['panel_refreshes']) for e in events if e.get('step') == 'mark']
    bmp, = directory.glob('*.bmp')
    reading = heap.read(directory)
    if not shots or not marks or not reading.peaks:
        raise ValueError('Incomplete clipping capture')
    return (files, shots, marks, capture.sha(bmp), capture.sha(directory / 'steps'),
            panel(directory), reading.marks, reading.peaks), proof


def clippings(roots, parents):
    result = {}
    for orientation in (0, 3):
        for group in ('bookmarks', 'clippings'):
            part = f'x3-o{orientation}-{group}'
            states, rows = zip(*(clipping_state(root / part) for root in roots))
            if any(state != states[0] for state in states):
                raise ValueError(f'{part}: difference outside the export minute')
            if len({r[1] for r in rows[:parents]}) < 2:
                raise ValueError(f'{part}: need two different parent minutes')
            result[part] = rows
    return result


def prove(case, parent, candidate, parent_elf=None, candidate_elf=None):
    roots = parent + candidate
    if min(len(parent), len(candidate)) < 2 or len({d.resolve() for d in roots}) != len(roots):
        raise ValueError('Need at least two distinct runs on each side')
    if case == 'sd-list/x3-cold':
        return 'Fixture time', clippings(roots, len(parent))
    if not parent_elf or not candidate_elf:
        raise ValueError('Supply both ELFs for the request check')
    return 'Inside the parent range by placement', stock(case, roots, len(parent), parent_elf, candidate_elf)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('case')
    for side in ('parent', 'candidate'):
        parser.add_argument('--' + side, nargs='+', required=True, type=Path)
        parser.add_argument('--' + side + '-elf', type=Path)
    args = parser.parse_args()
    try:
        label, proof = prove(**vars(args))
    except (ValueError, OSError, KeyError, IndexError) as error:
        parser.exit(1, f'{args.case}: {error}\n')
    print(label, json.dumps(proof))
