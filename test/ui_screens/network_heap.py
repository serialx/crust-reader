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

For network cases, supply both matching ELFs to replay each boot without verified network paths.
Keep the raw peak, diagnostic probes and every exclusion. Judge all bytes at settled marks.
Use --requests on a single pair to check new allocation sizes separately, including offline cases.
"""
import argparse
from bisect import bisect_right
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


class Symbols:
    """Look up an actual return PC, not the closest preceding symbol across a gap."""
    def __init__(self, lines):
        self.ranges = {}
        for line in lines:
            fields = line.split(None, 3)
            if len(fields) == 4 and fields[2] in ('T', 't', 'W', 'w'):
                start, size = (int(v, 16) for v in fields[:2])
                if size:
                    self.ranges[start] = (start + size, fields[3])
        if not self.ranges:
            raise ValueError('No code symbols in ELF')
        self.starts = sorted(self.ranges)

    def get(self, pc):
        i = bisect_right(self.starts, pc) - 1
        if i >= 0:
            end, name = self.ranges[self.starts[i]]
            if pc < end:
                return name
        return None


@lru_cache(maxsize=12)
def allocation_sites(elf):
    tool = 'riscv32-esp-elf-nm'
    nm = shutil.which(tool) or Path.home() / '.platformio/packages/toolchain-riscv32-esp/bin' / tool
    return Symbols(subprocess.check_output([nm, '-SC', elf], text=True).splitlines())


# Require ownership at the allocating end of the chain. An application callback
# does not become network code because tcpip_thread is further down the stack.
# Direct ownership paths. A generic allocator or a suffix deep in a callback is insufficient.
NETWORK_PATHS = (
    (DRIVER,), ('mdns_priv_send_packets',), ('ieee80211_set_appie',),
    ('calloc', 'rc_enable_trc'), ('calloc', 'esp_handle_beacon_probe'),
    ('heap_caps_calloc', 'esp_timer_create', 'os_timer_setfn', 'cnx_sta_associated'),
    ('heap_caps_calloc', 'esp_timer_create', 'os_timer_setfn', 'pm_start'),
    ('mem_malloc', 'pbuf_alloc'), ('mem_malloc', 'esp_pbuf_allocate'),
    ('mem_malloc', 'do_memp_malloc_pool'), ('mem_malloc', 'dhcp_start'),
    ('mem_malloc', 'sys_mbox_new'), ('xQueueGenericCreate', 'sys_mbox_new'),
    ('mem_malloc', 'sys_thread_sem_init'), ('xQueueGenericCreate', 'sys_thread_sem_init'),
    ('pthread_setspecific', 'sys_thread_sem_init'),
)
NETWORK_STARTS = {path[0] for path in NETWORK_PATHS}
FLOOR = 'trustedtime::(anonymous namespace)::writeFloor(long long)'
# lib/TrustedTime/TrustedTime.cpp:45–49,60–61. Only these NVS operations
# executed directly by the SNTP callback may cross the application boundary.
OPEN_NVS = ('nvs_open_from_partition', 'Preferences::begin')
FLOOR_PATHS = (
    OPEN_NVS, ('nvs::NVSPartitionManager::open_handle', *OPEN_NVS),
    ('esp_partition_find', 'esp_partition_is_flash_region_writable', 'main_flash_region_protected',
     'esp_flash_write', 'nvs::Page::writeEntry', 'nvs::Page::writeItem', 'nvs::Storage::writeItem',
     'nvs_set_i64', 'Preferences::putLong64'),
)
FLOOR_STARTS = {path[0] for path in FLOOR_PATHS}


def network_chain(stack, sites):
    """Return the verified ownership path or leave the allocation charged."""
    # Three heap frames precede the allocating site. The Wi-Fi driver
    # frame itself belongs to libpp.a(esf_buf.o), not a generic heap API.
    first = caller(stack, sites)
    if first in NETWORK_STARTS:
        for path in NETWORK_PATHS:
            if path[0] == first and all(caller(stack, sites, i) == fn for i, fn in enumerate(path[1:], 4)):
                return path
    if first and first.partition('(')[0] in FLOOR_STARTS:
        names = tuple(sites.get(pc) for pc, in struct.iter_unpack('<I', stack[12:]))
        for path in FLOOR_PATHS:
            n = len(path)
            if (tuple((name or '').partition('(')[0] for name in names[:n]) == path
                    and names[n:n+4] == (FLOOR, 'sntp_sync_time', 'sntp_set_system_time', 'sntp_recv')):
                return names[:n+4]
    return ()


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
    """Replay all events twice in lockstep. Only the second total omits network chains."""
    raw, adjusted, omitted = [], [], []
    first = None
    for index, (kind, pointer, size, old, stack) in enumerate(events):
        if first is None or (pointer, size, stack) == first:
            first = pointer, size, stack
            raw.append(0)
            adjusted.append(0)
            live, total, excluded = {}, 0, 0
        if kind == 2 or pointer or not size:  # A refused realloc keeps the old block.
            for address in (pointer,) if kind == 2 else (old, pointer):
                amount, skip = live.pop(address, (0, 0))
                total -= amount
                excluded -= skip
            if kind != 2 and pointer:
                amount = ((size + 3) & ~3) + 4
                chain = network_chain(stack, sites) if sites else ()
                live[pointer] = amount, amount if chain else 0
                total += amount
                if chain:
                    excluded += amount
                    omitted.append(dict(mark=f'boot {len(raw)}', kind='network', request=size,
                                        bytes=amount, site=' > '.join(chain), event=index))
        raw[-1] = max(raw[-1], total)
        adjusted[-1] = max(adjusted[-1], total - excluded)
    if not raw:
        raise ValueError('The allocation trace is empty')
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
    sites = allocation_sites(elf) if elf else {}
    raw, adjusted, omitted = peaks(events, sites)
    blocks = []
    for mark in marks:
        file = mark.get('file', '')
        if file != f"heaps/{mark['name']}.json" or Path(file).name != mark['name'] + '.json':
            blocks.append(None)
        else:
            blocks.append(mark_blocks(path.parent / file, mark['name'], mark['free'], events, sites))
    evidence = dict(marks=blocks, network_peaks=adjusted if elf else None, omitted=omitted)
    return Reading(rows, raw, evidence)


def settled_marks(reading):
    """Remove only the bounded probe sequence, keeping the settled mark mandatory."""
    names = [row[0] for row in reading.marks]
    if 'tls-in-flight' not in names:
        if any(name.startswith('tls-probe-') for name in names) or {'server', 'tls', 'retry'} <= set(names):
            raise ValueError('Missing settled tls proof, capture the new web steps')
        return reading, []
    start = names.index('tls-in-flight')
    stop = names.index('tls')
    count = stop - start - 1
    if (not 2 <= count <= 10 or names.count('tls') != 1 or names.count('tls-in-flight') != 1
            or names[start + 1:stop] != [f'tls-probe-{i + 1}' for i in range(count)]):
        raise ValueError('Incomplete tls settlement probes')
    a, b = reading.marks[stop-2:stop]
    if (a[1], a[3]) != (b[1], b[3]):
        raise ValueError('Unstable tls probes')
    def keep(rows):
        return rows[:start] + rows[stop:]
    evidence = reading.evidence
    if evidence:
        evidence = dict(evidence, marks=keep(evidence['marks']))
    return Reading(keep(reading.marks), reading.peaks, evidence), reading.marks[start:stop]


def replayed_readings(parent, candidate):
    """Use the same basis for the whole ladder. Never adjust free or largest."""
    readings = [*parent, *candidate]
    if not all(r.evidence and r.evidence.get('network_peaks') is not None for r in readings):
        return parent, candidate, []
    omitted = []

    def side(label, inputs):
        result = []
        for number, r in enumerate(inputs, 1):
            peaks = r.evidence['network_peaks']
            if len(peaks) != len(r.peaks) or any(not 0 <= a <= b for a, b in zip(peaks, r.peaks)):
                raise ValueError('Inconsistent network peak evidence')
            omitted.extend(dict(block, side=label, reading=number) for block in r.evidence['omitted'])
            result.append(Reading(r.marks, peaks))
        return result

    return side('parent', parent), side('candidate', candidate), omitted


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
    probes, omitted = [], []
    if network:
        def settled(side, inputs):
            result = []
            for number, reading in enumerate(inputs, 1):
                value, samples = settled_marks(reading)
                result.append(value)
                if samples:
                    probes.append(dict(side=side, reading=number, samples=samples))
            return result

        parent, candidate = settled('parent', parent), settled('candidate', candidate)
    raw = differences(parent, candidate, shift)
    if network:
        parent, candidate, omitted = replayed_readings(parent, candidate)
    replay = differences(parent, candidate, shift) if omitted else raw
    # Keep the original class for passing comparisons. A replay can expose a
    # loss even when the network was busier on the parent than the candidate.
    rows = replay if any(r['class'] == 'rise' and r['metric'] == 'peak in use'
                         for r in raw + replay) else raw
    rise = any(row['class'] == 'rise' for row in rows)
    untraced = parent[0].peaks is None and (
        release or any(row['class'] == 'not traced' and row['worse'] > RISE_LIMIT for row in rows))
    result = dict(network=network, readings=list(taken), shift=shift, release=release, rows=rows, omitted=omitted)
    if probes:
        result['probes'] = probes
    if omitted:
        result.update(raw_rows=raw, replayed_rows=replay)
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
    for probe in result.get('probes', []):
        print('  recorded {side} {reading}: {samples}'.format(**probe))
    for key in ('raw_rows', 'replayed_rows'):
        for row in result.get(key, []):
            if row['metric'] == 'peak in use':
                print(f"  {key} {row['mark']}: {row['parent']} -> {row['candidate']}")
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
