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
status: 0 accept or record, 1 a rise or new request, 2 input error, 3 more readings needed.

For network cases, traced snapshots can identify one Wi-Fi frame or a complete clock draw in flight.
Only free heap is adjusted at a mark. Give both matching ELFs to recompute boot peaks without a lone
driver frame. Without paired evidence the corresponding values stay raw. Use --requests on a single
pair to check new request sizes separately, including offline cases. The report lists every exclusion.
"""
import argparse
from collections import Counter, namedtuple
from functools import lru_cache
import json
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys

METRICS = ('free', 'min_free', 'largest')
# Bytes. In step 45 no accepted rise of the peak was above 228 (the plugin hub on X4), and the
# smallest declared one was 1,368 (the sleeping Hotspot page on X4).
RISE_LIMIT = 256
LADDER = ((1, 1), (3, 3), (6, 3))  # readings of the parent and the candidate
CLASSES = ('equal', 'better', 'inside the range', 'placement', 'not traced', 'small rise', 'rise')
# marks: (name, free, min_free, largest) rows. peaks: bytes in use for each boot, None without a trace.
Reading = namedtuple('Reading', 'marks peaks evidence', defaults=[None])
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
    if family == 'toast' and match[1].startswith('join-'):
        return True
    if family == 'sync':
        return match[1] not in ('vocabulary', 'recover', 'edit')
    return family in NETWORK_FAMILIES or match[1].removeprefix('back-').startswith(NETWORK)


DRIVER = 'esf_buf_alloc_dynamic'
PRINT = 'Print::vprintf(char const*, void*)'
OPEN = 'SDCardManager::openFileForRead(char const*, char const*, FsFile&)'
# (requested, charged, resolved site) of the complete X3 draw at clock sync.
# The snapshot resolver attributes the interrupt to its X3BandTransfer caller.
DRAW = (
    (7920, 8196, 'freeink::X3BandTransfer::prepare()'),
    (40, 56, 'freeink::RustPanelDriver::prepareResidentTextSource(freeink::EpdBus&, XpDisplaySource&)'),
    (8, 24, 'freeink::X3BandTransfer::prepare()'),
    (7920, 7940, '<xp_ffi::app::scene::list::layered::Storage>::new'),
    (248, 276, '<xp_ffi::app::scene::list::layered::Storage>::new'),
    (148, 164, 'xp_ui_plan_create'),
    (1024, 1040, '<xp_ffi::ui_plan::Plan>::append'),
    (1024, 1040, '<xp_ffi::ui_plan::Arena>::put::<xp_ffi::ui_plan::RunPosition>'),
)


@lru_cache(maxsize=12)
def allocation_sites(elf):
    """Map the return PCs of the relevant stack frames in the matching image."""
    tool = 'riscv32-esp-elf-nm'
    nm = shutil.which(tool) or Path.home() / '.platformio/packages/toolchain-riscv32-esp/bin' / tool
    text = subprocess.check_output([nm, '-SC', elf], text=True)
    sites = {}
    for line in text.splitlines():
        fields = line.split(None, 3)
        if len(fields) == 4 and fields[2] in ('T', 't') and fields[3] in (DRIVER, PRINT, OPEN):
            start, size = (int(v, 16) for v in fields[:2])
            sites.update(dict.fromkeys(range(start, start + size), fields[3]))
    if not sites:
        raise ValueError(f'No allocation symbols in {elf}')
    return sites


def allocations(data):
    """Yield HTRC v2 events in snapshot index order. Keep failed reallocs."""
    if data[:8] != b'HTRC\x02\0\0\0':
        raise ValueError('Not a version 2 allocation trace')
    at = 8
    while at < len(data):
        if at + 24 > len(data):
            raise ValueError('The allocation trace is cut off')
        kind, frames, pointer, size, old, _ = struct.unpack_from('<HHIIIQ', data, at)
        stack = data[at + 24:at + 24 + 4 * frames]
        if len(stack) != 4 * frames or kind not in (1, 2, 3):
            raise ValueError('The allocation trace is damaged')
        at += 24 + 4 * frames
        yield kind, pointer, size, old, stack


def caller(stack, sites, frame=3):
    # multi_heap_malloc, heap_caps_aligned_alloc_base, heap_caps_malloc, caller
    if len(stack) >= (frame + 1) * 4:
        return sites.get(struct.unpack_from('<I', stack, frame * 4)[0])
    return None


def peaks(events, sites):
    """Recompute the maximum over *all* events, including events below the raw peak."""
    raw, adjusted, contributors = [], [], []
    first = None
    for index, (kind, pointer, size, old, stack) in enumerate(events):
        # A restart makes the first allocation of the boot again.
        if first is None or (pointer, size, stack) == first:
            first = pointer, size, stack
            raw.append(0)
            adjusted.append(0)
            contributors.append({})
            live, frames, total = {}, {}, 0
        if kind == 2 or pointer or not size:  # A refused realloc keeps the old block.
            for address in (pointer,) if kind == 2 else (old, pointer):
                total -= live.pop(address, 0)
                frames.pop(address, None)
            if kind != 2 and pointer:
                live[pointer] = ((size + 3) & ~3) + 4
                total += live[pointer]
                if kind == 1 and size == 2312 and caller(stack, sites) == DRIVER:
                    frames[pointer] = index
        raw[-1] = max(raw[-1], total)
        if len(frames) == 1:
            address, event = next(iter(frames.items()))
            contributors[-1][event] = max(contributors[-1].get(event, 0), total)
            total_at_event = total - live[address]
        else:
            total_at_event = total
        adjusted[-1] = max(adjusted[-1], total_at_event)
    if not raw:
        raise ValueError('The allocation trace is empty')
    # Only events above the recomputed peak needed an exclusion.
    omitted = [dict(mark=f'boot {i + 1}', kind='driver', bytes=2316, site=DRIVER, event=event)
               for i, values in enumerate(contributors) for event, value in values.items() if value > adjusted[i]]
    return raw, adjusted, omitted


def boot_peaks(data):
    """The unadjusted bytes in use in each boot of a trace.bin."""
    return peaks(allocations(data), {})[0]


def mark_blocks(path, mark, free, events, sites):
    """Match live blocks to the trace. No guesses from a free-heap delta."""
    if not path.is_file():
        return None
    snapshot = json.loads(path.read_bytes())
    heaps = snapshot['heaps']
    if any(h['corrupt'] for h in heaps):
        raise ValueError(f'Corrupt heap in {path}')
    limit = snapshot.get('traceEvents', 0)
    if (not snapshot.get('traced') or snapshot.get('missing') != 0 or not 0 < limit <= len(events)
            or sum(h['infoFree'] for h in heaps) != free):
        return None
    driver, draw = [], []
    for region in heaps:
        count = len(region['sites'])
        if len(region['blocks']) != 4 * count or len(region['ev']) != count:
            raise ValueError(f'Incomplete block table in {path}')
        for i, site in enumerate(region['sites']):
            offset, charge, kind, request = region['blocks'][4 * i:4 * i + 4]
            if kind != 2 or site < 0:
                continue
            fn = snapshot['siteNames'][site]['fn']
            signature = request, charge, fn
            frame = request == 2312 and re.fullmatch(DRIVER + r'(?:\+0x[0-9a-f]+)?', fn)
            if not frame and not (mark == 'syncing' and signature in DRAW):
                continue
            event = region['ev'][i]
            if not 0 <= event < limit:
                return None
            op, pointer, size, _, stack = events[event]
            # The ESP heap pointer follows the block header and poison prefix.
            if (op, pointer, size) != (1, region['start'] + offset + 12, request):
                return None
            # A reused address must not inherit the site of its previous allocation.
            if any(ptr == pointer or (old == pointer and (ptr or not length))
                   for _, ptr, length, old, _ in events[event + 1:limit]):
                return None
            block = dict(mark=mark, bytes=charge, site=fn, event=event)
            if frame:
                if sites and caller(stack, sites) != DRIVER:
                    return None
                driver.append(dict(block, kind='driver'))
            else:
                draw.append((signature, dict(block, kind='display')))
    result = driver if len(driver) == 1 and driver[0]['bytes'] in (2316, 2436) else []
    if len({b['event'] for _, b in draw}) == len(DRAW) and Counter(key for key, _ in draw) == Counter(DRAW):
        result.extend(block for _, block in draw)
    return result


def capture_file(path):
    path = Path(path)
    if path.is_dir():
        files = [path / name for name in ('run/run.jsonl', 'run.jsonl', 'heap.json') if (path / name).is_file()]
        if not files:
            raise ValueError(f'No run.jsonl or heap.json in {path}')
        path = files[0]
    return path


def read(path, elf=None):
    """Preserve raw readings. Only judge() with network=True uses available evidence."""
    path = capture_file(path)
    marks = []
    if path.suffix == '.json':
        saved = json.loads(path.read_text())
        # Saved summaries have no live trace evidence. Never import an exclusion from them.
        if isinstance(saved, dict):
            if not saved['marks'] or saved['peaks'] == []:
                raise ValueError(f'Empty heap summary in {path}')
            return Reading(saved['marks'], saved['peaks'])
        rows = [tuple(row) for row in saved]
    else:
        records = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        marks = [e for e in records if e.get('step') == 'heap']
        if any(e.get('ok') is False or any(h['corrupt'] for h in e.get('heaps', [])) for e in marks):
            raise ValueError(f'Failed or corrupt heap mark in {path}')
        rows = [(e['name'], *(e[metric] for metric in METRICS)) for e in marks]
    if not rows:
        raise ValueError(f'No heap marks in {path}')
    trace = path.with_name('trace.bin')
    if not trace.is_file():
        return Reading(rows, None)
    events = list(allocations(trace.read_bytes()))
    # Most offline captures never request a frame and need no symbol lookup.
    sites = allocation_sites(elf) if elf and any(e[2] == 2312 for e in events) else {}
    raw, adjusted, omitted = peaks(events, sites)
    blocks = []
    for mark in marks:
        file = mark.get('file', '')
        if file != f"heaps/{mark['name']}.json" or Path(file).name != mark['name'] + '.json':
            blocks.append(None)
        else:
            blocks.append(mark_blocks(path.parent / file, mark['name'], mark['free'], events, sites))
    evidence = dict(marks=blocks, peaks=adjusted if elf else None, omitted=omitted)
    return Reading(rows, raw, evidence)


def adjusted_readings(parent, candidate):
    """Require evidence on both sides of a metric or leave that metric raw."""
    readings = [*parent, *candidate]
    # A web run may end before a restart. Compare a boot only where both
    # sides reached it, and use the same basis for every sample in its range.
    paired_boot = set()
    mixed_boot = set()
    boots = min(max(len(r.peaks or []) for r in side) for side in (parent, candidate))

    def driver_at(r, i):
        return bool(r.evidence and r.evidence['peaks'] is not None
                    and r.evidence['peaks'][i] < r.peaks[i])

    for i in range(boots):
        evidence = [driver_at(r, i) for r in readings if i < len(r.peaks)]
        if all(evidence):
            paired_boot.add(i)
        elif any(evidence):
            mixed_boot.add(i)

    # mark_blocks returns at most one driver and one complete display draw.
    # Match by kind and total charge, never by event number or address.
    def signature(blocks):
        charges = Counter()
        for block in blocks or []:
            charges[block['kind']] += block['bytes']
        return set(charges.items())

    common = []
    paired = []
    for i in range(len(readings[0].marks)):
        signatures = [signature(r.evidence['marks'][i]) if r.evidence else set() for r in readings]
        common.append(set.intersection(*signatures))
        # Keep the entire mark raw if even one sample lacks an exclusion.
        paired.append(all(s == common[-1] for s in signatures))
    omitted, unmatched = [], []

    def side(label, inputs):
        result = []
        for number, r in enumerate(inputs, 1):
            marks = list(r.marks)
            peaks = list(r.peaks) if r.peaks else None
            blocks = []
            for i in range(len(peaks or [])):
                boot = f'boot {i + 1}'
                if i in paired_boot:
                    peaks[i] = r.evidence['peaks'][i]
                    blocks.extend(b for b in r.evidence['omitted'] if b['mark'] == boot)
                elif i in mixed_boot and not driver_at(r, i):
                    unmatched.append(dict(side=label, reading=number, mark=boot, kind='driver',
                                          bytes=2316, missing=True))
            for i, available in enumerate(paired):
                extra = r.evidence['marks'][i] if r.evidence else None
                if not extra:
                    continue
                name, free, low, largest = marks[i]
                if available:
                    marks[i] = (name, free + sum(b['bytes'] for b in extra), low, largest)
                    blocks.extend(extra)
                else:
                    for kind, size in sorted(signature(extra) - common[i]):
                        unmatched.append(dict(side=label, reading=number, mark=name, kind=kind, bytes=size))
            omitted.extend(dict(b, side=label, reading=number) for b in blocks)
            result.append(Reading(marks, peaks))
        return result

    old = side('parent', parent)
    new = side('candidate', candidate)
    return old, new, omitted, unmatched


def request_log(path, elf):
    """Pair the SDK's open-failure Print calls with their messages in trace order."""
    root = capture_file(path).parent
    sites = allocation_sites(elf)
    sizes, printed = Counter(), []
    for index, (kind, pointer, size, _, stack) in enumerate(allocations((root / 'trace.bin').read_bytes())):
        if kind == 2 or not size:
            continue
        # Print::vprintf <- Print::printf <- SDCardManager::openFileForRead.
        # A refusal or another caller of the same size cannot use this exemption.
        log = (kind == 1 and pointer != 0 and size >= 65
               and caller(stack, sites) == PRINT and caller(stack, sites, 5) == OPEN)
        sizes[kind, size, log] += 1
        if log:
            printed.append((index, size))

    lines = []
    lengths = {size for _, size in printed}
    for line in (root / 'console.jsonl').read_text().splitlines():
        text = json.loads(line).get('line', '')
        # SDCardManager.cpp adds a newline. Print.cpp allocates one more byte for NUL.
        size = len(text.encode()) + 2
        match = re.fullmatch(r'\[([0-9]+)\] (\[\w+\] Failed to open file for reading: .+)', text)
        if not match or size not in lengths:
            continue
        # A generated EPUB directory includes a fixed-width FAT time, independent of millis().
        body = re.sub(r'(/\.crosspoint/epub_[0-9]+_[0-9]+_)[0-9]{10}/', r'\1##########/', match[2])
        lines.append((size, match[1], body))

    # openForPaint logs the same text without the SDK allocation. A console line of
    # the same length elsewhere need not invalidate the entire trace. An event is
    # unambiguous only if its earliest and latest ordered matches are the same line.
    def align(events, positions):
        return [next((i for i in positions if lines[i][0] == size), None) for _, size in events]

    first = align(printed, iter(range(len(lines))))
    if None in first:
        return sizes, []  # Missing or reordered messages.
    last = align(reversed(printed), reversed(range(len(lines))))
    return sizes, [(index, size, *lines[i][1:]) if i == j else None
                   for (index, size), i, j in zip(printed, first, reversed(last))]


def requests(parent, candidate, parent_elf, candidate_elf):
    """Compare requested sizes on a pair, separately from free space and peaks."""
    old, before = request_log(parent, parent_elf)
    new, after = request_log(candidate, candidate_elf)
    added = new - old
    omitted = []
    if len(before) == len(after):
        for left, right in zip(before, after):
            if left is None or right is None:
                continue
            _, length, previous, message = left
            _, size, millis, body = right
            if body != message or length == size or size - length != len(millis) - len(previous):
                continue
            added[1, size, True] -= 1
            for side, (event, count, stamp, _) in [('parent', left), ('candidate', right)]:
                omitted.append(dict(side=side, reading=1, mark=f'millis={stamp}', kind='log',
                                    bytes=count, site=PRINT, event=event))
    # As before, only a size absent on the parent is new. Keep unrelated allocations separate.
    findings = sorted([kind, size, count] for (kind, size, log), count in added.items()
                      if count > 0 and not old[kind, size, log])
    return dict(new=findings, omitted=omitted)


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
    raw = differences(parent, candidate, shift)
    omitted, unmatched = [], []
    if network:
        parent, candidate, omitted, unmatched = adjusted_readings(parent, candidate)
    rows = differences(parent, candidate, shift) if omitted else raw
    rise = any(row['class'] == 'rise' for row in rows)
    untraced = parent[0].peaks is None and (
        release or any(row['class'] == 'not traced' and row['worse'] > RISE_LIMIT for row in rows))
    result = dict(network=network, readings=list(taken), shift=shift, release=release, rows=rows, omitted=omitted)
    if unmatched:
        result['unmatched'] = unmatched
    if omitted:
        result['raw_rows'] = raw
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
    for block in result.get('unmatched', []):
        if block.get('missing'):
            print('  {side} {reading} {mark} missing {kind} {bytes} B, using raw peak'.format(**block))
        else:
            print('  unmatched {side} {reading} {mark} {kind} {bytes} B, using raw mark'.format(**block))
    for block in result.get('omitted', []):
        print('  omitted {side} {reading} {mark} {kind} {bytes} B {site} event {event}'.format(**block))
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
    for side in ('parent', 'candidate'):
        p.add_argument('--' + side + '-elf', type=Path, help='matching firmware.elf for peak call sites')
    p.add_argument('--requests', action='store_true',
                   help='also check new allocation sizes on one pair with both ELFs and console logs')
    p.add_argument('--shift', type=int, default=0,
                   help='explained constant change of free and minimum heap in bytes, for example -2048')
    tier = p.add_mutually_exclusive_group()
    tier.add_argument('--release', action='store_true', help='require traces, and three readings in a network case')
    tier.add_argument('--record', action='store_true', help='unit tier and join: report a network case, never fail it')
    args = p.parse_args()
    if bool(args.parent_elf) != bool(args.candidate_elf):
        p.error('supply both --parent-elf and --candidate-elf')
    if args.requests and (not args.parent_elf or len(args.parent) != 1 or len(args.candidate) != 1):
        p.error('--requests requires one pair and both ELFs')
    try:
        result = judge([read(path, args.parent_elf) for path in args.parent],
                       [read(path, args.candidate_elf) for path in args.candidate],
                       is_network(args.case), args.shift, args.release, args.record)
        if args.requests:
            check = requests(args.parent[0], args.candidate[0], args.parent_elf, args.candidate_elf)
            result['omitted'].extend(check['omitted'])
            if check['new']:
                print('New requests (kind, bytes, count):', check['new'])
                result['action'] = 'stop'
    except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.CalledProcessError) as error:
        print(f'{args.case}: {error}', file=sys.stderr)
        return 2
    report(args.case, result)
    return dict(accept=0, record=0, stop=1, more=3)[result['action']]


if __name__ == '__main__':
    sys.exit(main())
