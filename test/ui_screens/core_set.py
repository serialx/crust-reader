#!/usr/bin/env python3
"""Record which code each emulator case executes, derive the coverage core set and list unreached changes."""
import argparse
import base64
import bisect
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import runpy
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import zlib

import capture

HERE = capture.HERE
CORE = HERE / 'core_set.json'
PLUGIN = HERE / 'coverage.c'
# One full turn of the rotating eighth. After it the set must come from a new recording.
MAX_AGE = 8
REPEATS = 3  # executions of each function in the set, where the matrix has that many
BLOCK = 16   # bytes
FLASH, FLASH_SIZE, IRAM, IRAM_SIZE = 0x42000000, 0x800000, 0x40370000, 0x80000  # coverage.c
CASE = re.compile(r'(x3|x4)-o([0-3])-d([01])-(.+)')


# The case matrix

def split(name, groups):
    """machine, orientation, dark, group, theme of a capture.py case."""
    match = CASE.fullmatch(name)
    if not match:
        raise ValueError(f'Not a capture.py case: {name}')
    machine, orientation, dark, group = match.groups()
    theme = None
    if group not in groups:
        group, _, theme = group.rpartition('-t')
    if group not in groups:
        raise ValueError(f'Undeclared group: {name}')
    return machine, int(orientation), int(dark), group, None if theme is None else int(theme)


def suite():
    return json.loads((HERE / 'screens.json').read_text())


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()[:16]


def definitions(declared):
    """Digest of each group's settings and screens. A recording with another digest is old.

    `awake` only tells capture.py how long to wait before the first step, so it does not count.
    """
    return {g['id']: digest([declared['settings'], {k: v for k, v in g.items() if k != 'awake'}])
            for g in declared['groups']}


def matrix(index, declared):
    """Digest of each group's definition and cases."""
    groups = definitions(declared)
    return {name: digest([groups[name], sorted(cases)]) for name, cases in sorted(index.items())
            if not name.endswith('/')}


def some(names):
    names = list(names)
    return ', '.join(names[:6]) + (f' and {len(names) - 6} more' if len(names) > 6 else '')


def problems(core, index, step=None, declared=None):
    """Why this core set cannot be used for a step. Empty when it can."""
    declared = declared or suite()
    found = []
    if step is not None and step < core['step']:
        found.append(f"derived at step {core['step']}, after step {step}")
    if step is not None and step - core['step'] > MAX_AGE:
        found.append(f"derived at step {core['step']}, more than {MAX_AGE} steps before step {step}")
    now = matrix(index, declared)
    changed = sorted(g for g in now.keys() | core['groups'].keys() if now.get(g) != core['groups'].get(g))
    if changed:
        found.append(f'case matrix changed: {some(changed)}')
    names = set().union(*(cases for g, cases in index.items() if not g.endswith('/')))
    if gone := sorted(set(core['cases']) - names):
        found.append(f'undeclared cases: {some(gone)}')
    places = lambda cases: {(n[:2], split(n, now)[3]) for n in cases}
    if missing := sorted(places(names) - places(set(core['cases']) & names)):
        found.append(f'groups without a case: {some(map("/".join, missing))}')
    return found


def load(index, step):
    core = json.loads(CORE.read_text())
    if found := problems(core, index, step):
        raise ValueError('core set refused: ' + '. '.join(found) +
                         '. Derive it again (README, "Coverage core set") or force the full matrix with --full REASON')
    return core['cases']


# Recording

def build_plugin(identity, out):
    root = Path(identity['qemu']).parents[1]
    flags = ['-bundle', '-undefined', 'dynamic_lookup'] if platform.system() == 'Darwin' else ['-shared', '-fPIC']
    glib = shlex.split(subprocess.check_output(['pkg-config', '--cflags', 'glib-2.0'], text=True))
    subprocess.run(['cc', '-O2', *flags, '-I', str(root / 'include'), *glib, str(PLUGIN), '-o', str(out)], check=True)
    return out


def hook(plugin, runs):
    """Load the plugin into each `eink-qemu run` that a checked-in or retained runner starts.

    The command list is changed in place, so the capture manifest records the real command.
    """
    base = subprocess.Popen

    class Popen(base):
        def __init__(self, args, *rest, **kwargs):
            if isinstance(args, list) and args[1:2] == ['run'] and '--out' in args:
                out = Path(args[args.index('--out') + 1]).resolve()
                marks = out.with_name(out.name + '.coverage')
                args += ['--qemu-arg=-plugin', f'--qemu-arg={plugin},out={marks}']
                runs.append((Path(args[2]).resolve(), marks))
            super().__init__(args, *rest, **kwargs)
    subprocess.Popen = Popen


def image(build):
    build = Path(build)
    build = build if build.is_dir() else build.parent
    return {name: capture.sha(build / name) for name in ('firmware.bin', 'firmware.elf')}


def store(folder, name, marks, **fields):
    data = marks.read_bytes()
    if len(data) != (FLASH_SIZE + IRAM_SIZE) // BLOCK or not any(data):
        raise ValueError(f'Empty coverage of {name}: {marks}')
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / (name.replace('/', '+') + '.json')
    if path.exists():
        raise FileExistsError(path)
    path.write_text(json.dumps(dict(case=name, **fields, marks=base64.b64encode(zlib.compress(data)).decode())))
    marks.unlink()


def attach(args):
    """Run another capture script in this process and keep the coverage of all its emulator runs."""
    runs, code = [], 0
    with tempfile.TemporaryDirectory() as temporary:
        identity = json.loads(args.emulator_identity.read_text())
        hook(build_plugin(identity, Path(temporary) / 'coverage.so'), runs)
        script, *sys.argv = [args.command[0], *args.command]
        sys.path.insert(0, str(Path(script).resolve().parent))
        try:
            runpy.run_path(script, run_name='__main__')
        except SystemExit as stop:
            code = stop.code if isinstance(stop.code, int) else bool(stop.code)
    images, lost = {}, []
    for number, (build, marks) in enumerate(runs):
        images.setdefault(build, image(build))
        if marks.exists():
            store(args.records, f'{args.label}+{number}', marks, image=images[build])
        else:
            lost.append(str(marks))
    print(f'{len(runs) - len(lost)} emulator runs recorded in {args.records}')
    if lost or not runs:
        print('No coverage from:', lost or 'any run')
        return code or 1
    return code


def capture_cases(args):
    """Worker of `record`: capture exactly these cases of one machine, orientation and polarity."""
    if args.plugin:
        hook(args.plugin, [])
    groups = {g['id']: g for g in suite()['groups']}
    parts = [split(name, groups) for name in args.names]
    machine, orientation, dark = parts[0][:3]
    chosen = [groups[g] if t is None else
              dict(groups[g], theme=t, settings={**groups[g].get('settings', {}), 'uiTheme': t})
              for _, _, _, g, t in parts]
    capture.themes.variants = lambda *_: chosen
    sys.argv = ['capture.py', '--build', str(args.build), '--emulator-identity', str(args.emulator_identity),
                '--out', str(args.out), '--machines', machine, '--orientations', str(orientation),
                '--dark', str(dark), *(['--gdb', str(args.gdb)] if args.gdb else [])]
    capture.main()


def planned(path, index):
    """Case names from select_cases.py output or a plain list."""
    known = set().union(*index.values())
    names = [line for line in path.read_text().splitlines()
             if line and not line.startswith(('[', '#', 'full ', 'core '))]
    if unknown := sorted(set(names) - known):
        raise ValueError(f'Undeclared cases in the plan: {unknown}')
    return set(names)


def batches(names, groups, jobs):
    shards = defaultdict(list)
    for name in sorted(names):
        shards[split(name, groups)[:3]].append(name)
    size = max(4, min(16, len(names) // (jobs * 4) or 1))
    return [cases[i::-(-len(cases) // size)] for cases in shards.values() for i in range(-(-len(cases) // size))]


def record(args):
    from select_cases import inventory
    index, declared = inventory(), suite()
    names = planned(args.plan, index) if args.plan else set().union(*index.values())
    skipped = sorted(n for n in names if '/' in n)
    names = {n for n in names if '/' not in n}
    if not names:
        raise ValueError('No capture.py case in the plan')
    digests = definitions(declared)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    build = args.build.resolve()
    images = image(build)
    identity = json.loads(args.emulator_identity.read_text())
    plugin = None if args.no_coverage else build_plugin(identity, out / 'coverage.so')
    started, failed, runs, combined = time.monotonic(), [], [], None

    def one(item):
        number, cases = item
        attempt, done = 0, []
        while cases:
            root = out / f'{number:03}-{attempt}'
            command = [sys.executable, str(Path(__file__).resolve()), '_capture', '--build', str(build),
                       '--emulator-identity', str(args.emulator_identity.resolve()), '--out', str(root)]
            command += ['--plugin', str(plugin)] if plugin else []
            command += ['--gdb', str(args.gdb)] if args.gdb else []
            with (out / (root.name + '.log')).open('w') as log:
                code = subprocess.run([*command, '--', *cases], stdout=log, stderr=log).returncode
            path = root / 'manifest.json'
            part = json.loads(path.read_text()) if path.exists() else dict(runs=[], status='failed')
            if part['status'] == 'passed' and not code:
                done.append((root, part, part['runs']))
                break
            # capture.py prints each case, then stops at the first bad one. Keep that result and capture the rest.
            lines = (out / (root.name + '.log')).read_text().splitlines()
            bad = next((line for line in reversed(lines) if line in cases), cases[0])
            done.append((root, part, [run for run in part['runs'] if run['name'] != bad]))
            failed.append(f'{bad}: see {out / (root.name + ".log")}')
            captured = {run['name'] for run in part['runs']} | {bad}
            cases, attempt = [n for n in cases if n not in captured], attempt + 1
        return done

    with ThreadPoolExecutor(args.jobs) as pool:
        results = [r for done in pool.map(one, enumerate(batches(names, digests, args.jobs))) for r in done]
    for root, part, good in results:
        if combined is None and good:
            combined = {k: v for k, v in part.items() if k not in ('runs', 'error', 'host_seconds', 'status')}
        for run in good:
            if plugin:
                store(out / 'records', run['name'], root / run['artifact_dir'] / 'run.coverage', image=images,
                      group=digests[split(run['name'], digests)[3]], seconds=run['host_seconds'])
            run['artifact_dir'] = f'{root.name}/{run["artifact_dir"]}'
            for screen in run['screens']:
                screen['image'] = f'{root.name}/{screen["image"]}'
            runs.append(run)
    seconds = round(time.monotonic() - started, 3)
    if combined:
        combined.update(runs=sorted(runs, key=lambda r: r['name']), host_seconds=seconds,
                        status='failed' if failed else 'passed')
        capture.save(out / 'manifest.json', combined)
    print(f'{len(runs)} of {len(names)} cases captured in {seconds:.0f} s')
    if skipped:
        print(f'{len(skipped)} planned cases need their own runner: {", ".join(sorted({n.split("/")[0] for n in skipped}))}')
    print(*failed, sep='\n', end='\n' if failed else '')
    return bool(failed) or len(runs) != len(names)


# Images

def tool(name):
    found = shutil.which('riscv32-esp-elf-' + name)
    path = Path(found) if found else Path.home() / '.platformio/packages/toolchain-riscv32-esp/bin' / ('riscv32-esp-elf-' + name)
    if not path.exists():
        raise FileNotFoundError(f'{path}: put the RISC-V toolchain on PATH')
    return str(path)


def symbols(elf, kinds):
    """Address, size and name of each symbol. Aliases keep the first name."""
    text = subprocess.run([tool('nm'), '-S', '--defined-only', str(elf)],
                          check=True, capture_output=True, text=True).stdout
    found = {}
    for line in sorted(text.splitlines()):
        fields = line.split(None, 3)
        if len(fields) == 4 and fields[2] in kinds and int(fields[1], 16):
            found.setdefault(int(fields[0], 16), (int(fields[1], 16), fields[3]))
    return found


def functions(elf):
    """The functions in the recorded ranges."""
    return {address: row for address, row in symbols(elf, 'tTwW').items()
            if 0 <= address - FLASH < FLASH_SIZE or 0 <= address - IRAM < IRAM_SIZE}


def marks(row):
    return zlib.decompress(base64.b64decode(row['marks']))


def blocks(data):
    """Index of each executed 16-byte block. One byte of the recording holds its eight halfwords."""
    return {i for run in re.finditer(rb'[^\0]+', data) for i in range(*run.span())}


def finder(table):
    """Functions with at least one translated instruction in a recording."""
    order = sorted(table)
    cache = {}

    def owners(block, bits):
        base = FLASH + block * BLOCK if block * BLOCK < FLASH_SIZE else IRAM + block * BLOCK - FLASH_SIZE
        found = set()
        for address in (base + 2 * i for i in range(8) if bits >> i & 1):
            start = order[bisect.bisect_right(order, address) - 1]
            if start <= address < start + table[start][0]:
                found.add(start)
        return found

    def executed(data):
        found = set()
        for block in blocks(data):
            key = block, data[block]
            if key not in cache:
                cache[key] = owners(*key)
            found |= cache[key]
        return found
    return executed


def clean(name):
    """Drop hashes and compiler suffixes that move without a source change."""
    return re.sub(r'17h[0-9a-f]{16}E?|\.llvm\.\d+|(?:\.(?:constprop|isra|part|cold|\d+))+$|\$[0-9a-f]+$', '', name)


OUTLINED = 'OUTLINED_FUNCTION_'
LOW = re.compile(r'(\w+)\s+(\w+),(?:(\w+),(-?\d+)|(-?\d+)\((\w+)\))')
TARGET = re.compile(r'(?:0x)?([0-9a-f]+) <([^>]+?)(\+0x[0-9a-f]+)?>')
STORES = ('sb', 'sh', 'sw')
ACCESS = ('addi', 'lb', 'lbu', 'lh', 'lhu', 'lw', *STORES)


def normalize(name, lines, data):
    """Code of one function without what the linker decides: addresses and call lengths."""
    rows, known = [], {}  # known: registers that hold a link address
    for address, text in lines:
        step, _, comment = (part.strip() for part in text.replace('\t', ' ').partition('#'))
        operation, _, operands = step.partition(' ')
        fields = operands.split(',')
        target = TARGET.search(comment if operation in ('jalr', 'jr') else step)
        if target:
            place = int(target[1], 16) if target[2] == name else clean(target[2]) + (target[3] or '')
            if operation in ('jalr', 'jal', 'jr', 'j'):
                # A far call is auipc and jalr, a near one is jal. The linker chooses.
                if operation in ('jalr', 'jr') and rows and rows[-1][1].startswith('auipc'):
                    address = rows.pop()[0]
                step = 'call' if operation in ('jalr', 'jal') else 'j'
            else:
                step = step[:target.start()]
            rows.append((address, step, place))
            continue
        value, place = None, None
        if operation in ('lui', 'auipc'):
            value = (int(fields[1], 16) << 12) + (address if operation == 'auipc' else 0) & 0xffffffff
            step = f'{operation} {fields[0]},HIGH'
        elif operation == 'mv' and fields[1] in known:
            value = known[fields[1]]
            step, place = f'addi {fields[0]},{fields[1]}', data(value)
        elif operation == 'add' and (tables := known.keys() & fields[1:]):
            value = known[min(tables)]  # an index into a table, whose low part can come later
        elif operation in ACCESS and (match := LOW.fullmatch(step)):
            base, offset = match[3] or match[6], int(match[4] or match[5])
            if base in known or base == 'gp':
                step = f'{operation} {fields[0]},{base}'
                place = 'DATA' if base == 'gp' else data(known[base] + offset & 0xffffffff)
                if operation == 'addi' and base != 'gp':
                    value = known[base] + offset & 0xffffffff
        # An early exit restores saved registers. The code after it still has the old values.
        restore = operation == 'lw' and fields[0].startswith('s') and fields[1].endswith('(sp)')
        if operation not in STORES and not operation.startswith('b') and not restore:
            known.pop(fields[0], None)
        if value is not None:
            known[fields[0]] = value
        rows.append((address, step, place))
    ordinal = {address: i for i, (address, _, _) in enumerate(rows)}
    where = lambda place: f'line {ordinal.get(place, "?")}' if isinstance(place, int) else place
    return [step if place is None else f'{step} <{where(place)}>' for _, step, place in rows]


def data_names(elf):
    """Name the variable at a link address. Literals and merged variables have no stable name or offset."""
    table = symbols(elf, 'bBdDrRgGsSvV')
    order = sorted(table)

    def find(address):
        start = order[bisect.bisect_right(order, address) - 1] if order and address >= order[0] else None
        if start is None or address >= start + table[start][0]:
            return 'DATA'
        name = clean(table[start][1])
        return 'DATA' if name.startswith(('.L', 'anon.', '_MergedGlobals')) else f'{name}+{address - start}'
    return find


def bodies(elf):
    """Symbol and digest of the normalized code of each function."""
    text = subprocess.run([tool('objdump'), '-d', '--no-show-raw-insn', str(elf)],
                          check=True, capture_output=True, text=True).stdout
    raw, lines = {}, None
    for line in text.splitlines():
        if line.endswith('>:'):
            address, name = line[:-2].split(' <', 1)
            raw[int(address, 16)] = (name, lines := [])
        elif lines is not None and ':\t' in line:
            address, step = line.split(':\t', 1)
            lines.append((int(address, 16), step))
    data = data_names(elf)
    raw = {address: (name, normalize(name, lines, data)) for address, (name, lines) in raw.items()}
    # An outlined piece has a new number in each link. Name it by its own code.
    pattern = re.compile(rf'{OUTLINED}\d+')
    pieces = {name: digest([pattern.sub(OUTLINED, s) for s in code])
              for name, code in raw.values() if name.startswith(OUTLINED)}
    return {address: (clean(name), digest([pattern.sub(lambda m: pieces.get(m[0], '?'), s) for s in code]))
            for address, (name, code) in raw.items()}


def read_records(folders):
    rows = {}
    for folder in folders:
        for path in sorted(folder.glob('*.json')):
            row = json.loads(path.read_text())
            if row['case'] in rows:
                raise ValueError(f'Recorded twice: {row["case"]}')
            rows[row['case']] = row
    if not rows:
        raise ValueError('No records')
    return rows


# The core set

def cover(items, seconds, repeats, picked):
    """Greedy cover by gain per second: each bit `repeats` times, or as often as the cases have it."""
    need = [0] * (repeats + 1)  # need[k]: bits that lack more than k picks
    for data in items.values():
        for k in reversed(range(repeats)):
            need[k] |= need[k - 1] & data if k else data
    def take(data):
        for k in range(repeats):
            need[k] = need[k] & ~data | need[k + 1]
    for name in picked:
        take(items[name])
    gain = lambda name: bin(items[name] & need[0]).count('1') / max(seconds[name], 0.001)
    queue = {name: gain(name) for name in items if name not in picked}
    while need[0]:
        # A gain can only fall, so the best old value that did not fall is the best.
        while True:
            name = max(queue, key=lambda n: (queue[n], n))
            fresh = gain(name)
            if fresh == queue[name]:
                break
            queue[name] = fresh
        del queue[name]
        picked.append(name)
        take(items[name])
    return picked


def compact(items):
    """Drop the bits that no case has."""
    bits = {}
    result = {}
    for name, members in items.items():
        value = 0
        for member in members:
            value |= 1 << bits.setdefault(member, len(bits))
        result[name] = value
    return result, len(bits)


def choose(rows, table, groups):
    data = {name: marks(row) for name, row in rows.items()}
    seconds = {name: row['seconds'] for name, row in rows.items()}
    executed = finder(table)
    by_function, function_count = compact({n: executed(d) for n, d in data.items()})
    by_block, block_count = compact({n: blocks(d) for n, d in data.items()})
    picked = cover(by_function, seconds, REPEATS, [])
    picked = cover(by_block, seconds, 1, picked)
    place = lambda name: (name[:2], split(name, groups)[3])
    have = {place(n) for n in picked}
    for name in sorted(rows, key=lambda n: (seconds[n], n)):
        if place(name) not in have:
            have.add(place(name))
            picked.append(name)
    return picked, function_count, block_count


def derive(args):
    from select_cases import inventory
    index, declared = inventory(), suite()
    digests = definitions(declared)
    names = set().union(*(cases for g, cases in index.items() if not g.endswith('/')))
    rows = read_records(args.records)
    images = {json.dumps(r['image'], sort_keys=True) for r in rows.values()}
    if images != {json.dumps(image(args.elf), sort_keys=True)}:
        raise ValueError('The records do not all belong to this image')
    measured = {n: r for n, r in rows.items() if n in names and r['group'] == digests[split(n, digests)[3]]}
    # A new or changed case has no usable record. Keep it in the set until the next full recording.
    unmeasured = sorted(names - measured.keys())
    picked, function_count, block_count = choose(measured, functions(args.elf), digests)
    identity = json.loads(args.emulator_identity.read_text())
    total, chosen = (sum(r['seconds'] for r in part) for part in (measured.values(), [measured[n] for n in picked]))
    core = dict(step=args.step, revision=args.revision, image=json.loads(images.pop()),
                emulator={k: v for k, v in identity.items() if k not in ('cli', 'qemu', 'wire_plugin', 'heap_plugin', 'rom')},
                recorder_sha256=capture.sha(PLUGIN), recorded=len(measured), functions=function_count, blocks=block_count,
                seconds=dict(core=round(chosen, 1), recorded=round(total, 1)), unmeasured=unmeasured,
                groups=matrix(index, declared), cases=sorted({*picked, *unmeasured}))
    if found := problems(core, index, args.step, declared):
        raise ValueError(f'Derived set is not usable: {found}')
    capture.save(args.out, core)
    print(f'{len(core["cases"])} of {len(names)} cases, {len(unmeasured)} unmeasured. {function_count} functions, '
          f'{block_count} blocks. {chosen:.0f} of {total:.0f} s = {100 * chosen / total:.1f} %')


# New or changed functions that the selected cases do not execute

def matches(name, pattern):
    """Only * is special: names contain brackets."""
    return re.fullmatch('.*'.join(map(re.escape, pattern.split('*'))), name) is not None


def judge(changed, reached, names):
    """Unnamed functions, and the lines of the name list that match nothing."""
    missing = sorted(changed - reached)
    used, unnamed = Counter(), []
    for name in missing:
        hits = [p for p in names if matches(name, p)]
        used.update(hits)
        if not hits:
            unnamed.append(name)
    return missing, unnamed, [p for p in names if not used[p]]


def reasons(path):
    rows = {}
    for line in path.read_text().splitlines():
        if line.strip() and not line.startswith('#'):
            pattern, _, reason = line.partition('\t')
            if not reason.strip():
                raise ValueError(f'Expected PATTERN<TAB>REASON: {line}')
            rows[pattern] = reason.strip()
    return rows


def unreached(args):
    elf_image = capture.sha(args.candidate)
    rows = read_records(args.records)
    used = [r for r in rows.values() if r['image']['firmware.elf'] == elf_image]
    if not used:
        raise ValueError('No record belongs to the candidate image')
    if args.plan:
        from select_cases import inventory
        plan = {n for n in planned(args.plan, inventory()) if '/' not in n}
        if absent := sorted(plan - {r['case'] for r in used}):
            raise ValueError(f'Planned cases without a record of the candidate: {absent}')
    with ThreadPoolExecutor(3) as pool:
        old, new, table = (f.result() for f in (pool.submit(bodies, args.parent), pool.submit(bodies, args.candidate),
                                                pool.submit(functions, args.candidate)))
    known = set(old.values())
    changed = {a for a, row in new.items() if a in table and row not in known and not row[0].startswith(OUTLINED)}
    executed = finder(table)
    reached = set().union(*(executed(marks(row)) for row in used))
    text = subprocess.run([tool('c++filt')], input='\n'.join(clean(table[a][1]) for a in sorted(changed)),
                          check=True, capture_output=True, text=True).stdout.splitlines()
    # Drop the crate hashes: they are long and change with the compiler.
    title = {a: re.sub(r'\[[0-9a-f]{16}\]', '', name) for a, name in zip(sorted(changed), text)}
    names = reasons(args.named) if args.named else {}
    # One name can have several copies. It is reached when every changed copy is.
    lost = {title[a] for a in changed - reached}
    missing, unnamed, stale = judge(set(title.values()), set(title.values()) - lost, names)
    print(f'{len(used)} records of the candidate, {len(rows) - len(used)} of other images ignored')
    print(f'{len(title)} new or changed functions, {len(changed & reached)} executed, {len(missing)} names not executed')
    for pattern in names:
        print(f'[named] {sum(matches(n, pattern) for n in missing)} {pattern}: {names[pattern]}')
    print(f'[unnamed] {len(unnamed)}')
    print(*unnamed, sep='\n', end='\n' if unnamed else '')
    if stale:
        print('Named, but executed or unchanged:', *stale, sep='\n')
    return bool(unnamed or stale)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    commands = p.add_subparsers(dest='action', required=True)

    def add(name, run, text):
        command = commands.add_parser(name, help=text, description=text)
        command.set_defaults(run=run)
        return command
    c = add('record', record, 'Capture planned cases of one image and keep their coverage. compare.py reads the result.')
    c.add_argument('--plan', type=Path, help='select_cases.py output (default: every capture.py case)')
    c.add_argument('--jobs', type=int, choices=range(1, 11), default=4)
    c.add_argument('--no-coverage', action='store_true', help='capture only, for the parent side')
    w = add('_capture', capture_cases, 'Internal worker of record.')
    w.add_argument('--plugin', type=Path)
    w.add_argument('names', nargs='+')
    for x in (c, w):
        x.add_argument('--build', type=Path, required=True)
        x.add_argument('--emulator-identity', type=Path, required=True)
        x.add_argument('--out', type=Path, required=True)
        x.add_argument('--gdb', type=Path)
    a = add('attach', attach, 'Run another capture script and keep the coverage of its emulator runs.')
    a.add_argument('--emulator-identity', type=Path, required=True)
    a.add_argument('--records', type=Path, required=True)
    a.add_argument('--label', required=True, help='name of these runs in the records')
    a.add_argument('command', nargs=argparse.REMAINDER, metavar='SCRIPT ARGS')
    d = add('derive', derive, 'Derive the core set from the records of one image.')
    d.add_argument('records', type=Path, nargs='+')
    d.add_argument('--elf', type=Path, required=True)
    d.add_argument('--emulator-identity', type=Path, required=True)
    d.add_argument('--step', type=int, required=True)
    d.add_argument('--revision', required=True)
    d.add_argument('--out', type=Path, default=CORE)
    u = add('unreached', unreached, 'List new or changed functions that no recorded case executes.')
    u.add_argument('parent', type=Path, help='ui_oracle firmware.elf of the parent')
    u.add_argument('candidate', type=Path)
    u.add_argument('records', type=Path, nargs='+')
    u.add_argument('--plan', type=Path, help='require a record of each planned capture.py case')
    u.add_argument('--named', type=Path, help='lines of PATTERN<TAB>REASON for the hand-back')
    args = p.parse_args()
    if args.action == 'attach':
        args.command = args.command[args.command[:1] == ['--']:]
        if not args.command:
            p.error('attach needs a script')
    try:
        return args.run(args)
    except (ValueError, OSError) as error:
        p.exit(2, f'core_set.py: error: {error}\n')


if __name__ == '__main__':
    sys.exit(main())
