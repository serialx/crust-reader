#!/usr/bin/env python3
"""Judge paired heap readings of one case and say which readings to take next.

Judged are free heap and the largest free block at each mark, and the peak in use of each boot. The
peak comes from the allocator trace of `eink-qemu run --trace`, on both builds. The recorded minimum
is printed and never judged: it adds the low marks of separate heap regions, from different moments.
Better on the candidate is never a stop. Each value that differs gets a class:

  better             no candidate reading is worse than any parent reading
  inside the range   the worst candidate reading is not worse than the worst parent reading
  small rise         worse than that by at most RISE_LIMIT bytes
  rise               worse by more. Only this class can fail
  placement          the recorded minimum is lower, but the peak in use is not higher
  not traced         the recorded minimum is lower, and the peak was not measured

Take one reading per build first. A network case with a rise gets three readings per build, then six of
the parent and three of the candidate. Any other case is judged on the first pair. Without a trace, a
recorded minimum that is lower by more than RISE_LIMIT needs the same readings again with --trace. A
release or RC always needs traces, and three readings per build for a network case (--release). In the
unit tier and in a join, --record reports a network case after the first pair and does not fail. Exit
status: 0 accept or record, 1 a rise to report, 2 input error, 3 more readings needed.
"""
import argparse
from collections import namedtuple
import json
from pathlib import Path
import re
import struct
import sys

METRICS = ('free', 'min_free', 'largest')
# Bytes. In step 45 no accepted rise of the peak was above 228 (the plugin hub on X4), and the
# smallest declared one was 1,368 (the sleeping Hotspot page on X4).
RISE_LIMIT = 256
LADDER = ((1, 1), (3, 3), (6, 3))  # readings of the parent and the candidate
CLASSES = ('equal', 'better', 'inside the range', 'placement', 'not traced', 'small rise', 'rise')
# marks: (name, free, min_free, largest) rows. peaks: bytes in use for each boot, None without a trace.
Reading = namedtuple('Reading', 'marks peaks')
# Groups and supplement actions that use the radio, or enter from a screen
# that can. The offline fixtures (fixture-upd-, fixture-kosync-,
# fixture-koauth-, fixture-opds-, fixture-plugin- and fixture-hub-) stage
# their screen without the radio and never vary, so they are not listed.
NETWORK = ('wf-', 'settings-tap', 'prompt', 'wifi', 'fixture-wifi', 'transfer', 'calibre',
           'hotspot', 'ota', 'font-download', 'plugins', 'plugin-', 'opds', 'koreader',
           'reader-sync', 'clock', 'draw-sd-caption')
NETWORK_FAMILIES = ('web', 'opds', 'clock', 'plugin', 'complete', 'service')


def is_network(case):
    """Whether heap marks of a case ID from select_cases.py can vary."""
    family, _, name = case.rpartition('/')
    match = re.fullmatch(r'x[34]-(?:o[0-3]-)?(?:d[01]-)?(.+)', name)
    if not match:
        raise ValueError(f'Not a case ID: {case}')
    if family == 'sync':
        return match[1] not in ('vocabulary', 'recover', 'edit')
    return family in NETWORK_FAMILIES or match[1].removeprefix('back-').startswith(NETWORK)


def boot_peaks(data):
    """The most bytes in use in each boot of a trace.bin, with the allocator's own block sizes."""
    if data[:8] != b'HTRC\x02\0\0\0':
        raise ValueError('Not a version 2 allocation trace')
    peaks, live, total, first, at = [], {}, 0, None, 8
    while at < len(data):
        if at + 24 > len(data):
            raise ValueError('The allocation trace is cut off')
        kind, frames, pointer, size, old, _ = struct.unpack_from('<HHIIIQ', data, at)
        stack = data[at + 24:at + 24 + 4 * frames]
        if len(stack) != 4 * frames or kind not in (1, 2, 3):
            raise ValueError('The allocation trace is damaged')
        at += 24 + 4 * frames
        # A restart makes the first allocation of the boot again.
        if first is None or (pointer, size, stack) == first:
            first = pointer, size, stack
            peaks.append(0)
            live, total = {}, 0
        if kind == 2:
            total -= live.pop(pointer, 0)
        elif pointer or not size:  # A refused realloc keeps the old block.
            total -= live.pop(old, 0) + live.pop(pointer, 0)
            if pointer:
                live[pointer] = (size + 3 & ~3) + 4
                total += live[pointer]
        peaks[-1] = max(peaks[-1], total)
    if not peaks:
        raise ValueError('The allocation trace is empty')
    return peaks


def read(path):
    """The heap marks of one capture, and its peaks if trace.bin is beside run.jsonl."""
    path = Path(path)
    if path.is_dir():
        files = [path / name for name in ('run/run.jsonl', 'run.jsonl', 'heap.json') if (path / name).is_file()]
        if not files:
            raise ValueError(f'No run.jsonl or heap.json in {path}')
        path = files[0]
    if path.suffix == '.json':
        rows = [tuple(row) for row in json.loads(path.read_text())]
    else:
        events = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        events = [e for e in events if e.get('step') == 'heap']
        if any(e.get('ok') is False or any(h['corrupt'] for h in e.get('heaps', [])) for e in events):
            raise ValueError(f'Failed or corrupt heap mark in {path}')
        rows = [(e['name'], *(e[metric] for metric in METRICS)) for e in events]
    if not rows:
        raise ValueError(f'No heap marks in {path}')
    trace = path.with_name('trace.bin')
    return Reading(rows, boot_peaks(trace.read_bytes()) if trace.is_file() else None)


def classify(old, new, higher_is_better=True):
    """The class of one value and how many bytes its worst candidate reading is worse."""
    if higher_is_better:
        old, new = [-v for v in old], [-v for v in new]
    worse = max(new) - max(old)
    if set(old) == set(new):
        name = 'equal'
    elif max(new) <= min(old):
        name = 'better'
    elif worse <= 0:
        name = 'inside the range'
    else:
        name = 'small rise' if worse <= RISE_LIMIT else 'rise'
    return name, worse


def differences(parent, candidate, shift=0):
    """One row for each value. shift is an explained constant change of free heap."""
    readings = [*parent, *candidate]
    names = [mark[0] for mark in parent[0].marks]
    if any([mark[0] for mark in r.marks] != names for r in readings):
        raise ValueError('The readings have different heap marks')
    if len({r.peaks is None for r in readings}) != 1:
        raise ValueError('Trace all readings of both builds, or none')
    traced = parent[0].peaks is not None
    rows = []

    def add(mark, metric, old, new, name, worse):
        rows.append({'mark': mark, 'metric': metric, 'parent': old, 'candidate': new, 'worse': worse, 'class': name})

    if traced:
        counts = [[len(r.peaks) for r in side] for side in (parent, candidate)]
        if set(counts[0]) != set(counts[1]):  # A web capture can end before or after the restart.
            known = set(counts[1]) <= set(counts[0])
            add('end', 'boots', *counts, 'inside the range' if known else 'rise', None)
        for boot in range(min(map(max, counts))):
            old, new = ([r.peaks[boot] for r in side if boot < len(r.peaks)] for side in (parent, candidate))
            add(f'boot {boot + 1}', 'peak in use', old, new, *classify(old, new, False))
    peak = max((row['class'] for row in rows), key=CLASSES.index, default='not traced')
    for index, mark in enumerate(names):
        for column, metric in enumerate(METRICS, 1):
            old, new = ([r.marks[index][column] for r in side] for side in (parent, candidate))
            moved = new if metric == 'largest' else [value - shift for value in new]
            name, worse = classify(old, moved)
            if metric == 'min_free' and worse > 0:
                # The peak in use decides. It has its own rows.
                name = 'placement' if peak in ('equal', 'better') else peak
            add(mark, metric, old, new, name, worse)
    return rows


def judge(parent, candidate, network, shift=0, release=False, record=False):
    """Return the action (accept, record, more or stop) with the readings to have next."""
    taken = len(parent), len(candidate)
    if taken not in LADDER:
        raise ValueError(f'Expected 1+1, 3+3 or 6+3 readings, got {taken[0]}+{taken[1]}')
    rows = differences(parent, candidate, shift)
    rise = any(row['class'] == 'rise' for row in rows)
    untraced = parent[0].peaks is None and (
        release or any(row['class'] == 'not traced' and row['worse'] > RISE_LIMIT for row in rows))
    result = dict(network=network, readings=list(taken), shift=shift, release=release, rows=rows)
    if network and record and (rise or untraced):
        return dict(result, action='record')
    step = LADDER.index(taken)
    if network and (rise and taken != LADDER[-1] or release and step == 0):
        return dict(result, action='more', next=list(LADDER[step + 1]), trace=untraced)
    if rise:
        return dict(result, action='stop')
    if untraced:
        return dict(result, action='more', next=list(taken), trace=True)
    return dict(result, action='accept')


def report(case, result):
    print(f"{case}: {result['action']} after {'+'.join(map(str, result['readings']))} readings"
          + (f", take {'+'.join(map(str, result['next']))}{' with --trace' * result['trace']}"
             if result['action'] == 'more' else '')
          + (f", shift {result['shift']} bytes" if result['shift'] else ''))
    rows = [row for row in result['rows'] if row['class'] != 'equal']
    print(f"  {len(result['rows']) - len(rows)} of {len(result['rows'])} values equal"
          + ('' if any(row['metric'] == 'peak in use' for row in result['rows']) else ', peak in use not traced'))
    if rows:
        table = [('mark', 'metric', 'parent', 'candidate', 'bytes worse', 'class')]
        table += [(row['mark'], row['metric'], *(' '.join(map(str, row[side])) for side in ('parent', 'candidate')),
                   '-' if row['worse'] is None else f"{row['worse']:+d}", row['class']) for row in rows]
        widths = [max(map(len, column)) for column in zip(*table)]
        for line in table:
            print('  ' + '  '.join(cell.ljust(width) for cell, width in zip(line, widths)).rstrip())


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('case', help='case ID as printed by select_cases.py')
    p.add_argument('--parent', nargs='+', type=Path, required=True, help='case directories, run.jsonl or heap.json')
    p.add_argument('--candidate', nargs='+', type=Path, required=True)
    p.add_argument('--shift', type=int, default=0,
                   help='explained constant change of free and minimum heap in bytes, for example -2048')
    tier = p.add_mutually_exclusive_group()
    tier.add_argument('--release', action='store_true', help='require traces, and three readings in a network case')
    tier.add_argument('--record', action='store_true', help='unit tier and join: report a network case, never fail it')
    args = p.parse_args()
    try:
        result = judge([read(path) for path in args.parent], [read(path) for path in args.candidate],
                       is_network(args.case), args.shift, args.release, args.record)
    except (OSError, ValueError, KeyError) as error:
        print(f'{args.case}: {error}', file=sys.stderr)
        return 2
    report(args.case, result)
    return dict(accept=0, record=0, stop=1, more=3)[result['action']]


if __name__ == '__main__':
    sys.exit(main())
