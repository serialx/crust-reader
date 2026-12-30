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
import struct
import subprocess
import sys
import tempfile
import time
import zlib

import capture

HERE = capture.HERE
CORE = HERE / 'core_set.json'
LANES = HERE / 'lane_set.json'
PLUGIN = HERE / 'coverage.c'
# After eight steps the set must come from a new recording.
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


def on(names, machines):
    """The cases of these machines. The machine starts the name, after the prefix of a family."""
    return {n for n in names if n.rsplit('/', 1)[-1][:2] in machines}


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


def aged(chosen, step):
    if step is not None and step < chosen['step']:
        return [f"derived at step {chosen['step']}, after step {step}"]
    if step is not None and step - chosen['step'] > MAX_AGE:
        return [f"derived at step {chosen['step']}, more than {MAX_AGE} steps before step {step}"]
    return []


def problems(core, index, step=None, declared=None, machines=capture.MACHINES):
    """Why this core set cannot be used for a step on these machines. Empty when it can."""
    declared = declared or suite()
    found = aged(core, step)
    now = matrix(index, declared)
    changed = sorted(g for g in now.keys() | core['groups'].keys() if now.get(g) != core['groups'].get(g))
    if changed:
        found.append(f'case matrix changed: {some(changed)}')
    names = set().union(*(cases for g, cases in index.items() if not g.endswith('/')))
    if gone := sorted(set(core['cases']) - names):
        found.append(f'undeclared cases: {some(gone)}')
    places = lambda cases: {(n[:2], split(n, now)[3]) for n in cases}
    if missing := sorted(places(on(names, machines)) - places(set(core['cases']) & names)):
        found.append(f'groups without a case: {some(map("/".join, missing))}')
    return found


def load(index, step, machines=capture.MACHINES):
    core = json.loads(CORE.read_text())
    if found := problems(core, index, step, machines=machines):
        raise ValueError('core set refused: ' + '. '.join(found) +
                         '. Derive it again (README, "Coverage core set") or force the full matrix with --full REASON')
    return core['cases']


# Cases of the supplement families. They run beside the core set.

def families(index):
    """Digest of the cases of each supplement family."""
    return {name: digest(sorted(cases)) for name, cases in sorted(index.items()) if name.endswith('/')}


def lane_problems(lanes, index, step=None, machines=capture.MACHINES):
    """Why this lane set cannot be used for a step. Empty when it can.

    One case of a family is enough, on X3 if only that machine is asked for. X4 has no lane cases of its own.
    """
    chosen = on(lanes['cases'], machines if 'x3' in machines else capture.MACHINES)
    found = aged(lanes, step)
    now = families(index)
    changed = sorted(f for f in now.keys() | lanes['families'].keys() if now.get(f) != lanes['families'].get(f))
    if changed:
        found.append(f'supplement families changed: {some(changed)}')
    names = set().union(*(cases for g, cases in index.items() if g.endswith('/')))
    if gone := sorted(set(lanes['cases']) - names):
        found.append(f'undeclared cases: {some(gone)}')
    if absent := sorted(f for f in lanes['recorded'] if not any(n.startswith(f) for n in chosen)):
        found.append(f'recorded families without a case: {some(absent)}')
    return found


def load_lanes(index, step, machines=capture.MACHINES):
    lanes = json.loads(LANES.read_text())
    if found := lane_problems(lanes, index, step, machines):
        raise ValueError('lane set refused: ' + '. '.join(found) +
                         '. Derive it again (README, "Lane cases") or force the full matrix with --full REASON')
    return lanes['cases']


def choose_lanes(reached, known):
    """Greedy cover of the functions that no capture.py case executes. Returns each case with its gain.

    The X3 cases come first and cover all that X3 reaches, because a plan has only those by default.
    """
    picked = {}
    for names in (on(reached, capture.DEFAULT_MACHINES), set(reached)):
        left = set().union(*(reached[n] for n in names)) - known - set().union(*(reached[n] for n in picked))
        while left:
            name = max(sorted(names), key=lambda n: len(reached[n] & left))
            picked[name] = len(reached[name] & left)
            left -= reached[name]
    return picked


def derive_lanes(args):
    """The runs of one case can use several images, so functions are compared by name."""
    from select_cases import inventory
    index = inventory()
    names = set().union(*(cases for g, cases in index.items() if g.endswith('/')))
    find, title = {}, {}
    for elf in args.elf:
        table = functions(elf)
        find[capture.sha(elf)] = finder(table)
        title[capture.sha(elf)] = {address: clean(name) for address, (_, name) in table.items()}
    ordinary = set(title[capture.sha(args.elf[0])].values())
    known, reached, runs = set(), defaultdict(set), Counter()
    for row in read_records(args.records).values():
        elf = row['image']['firmware.elf']
        if elf not in find:
            raise ValueError(f'No --elf for the image of {row["case"]}')
        code = {title[elf][address] for address in find[elf](marks(row))}
        case = re.sub(r'\+\d+$', '', row['case'])
        if '/' not in case:
            known |= code
            runs['capture.py'] += 1
        elif case in names:
            reached[case] |= code & ordinary
        else:
            raise ValueError(f'Undeclared case: {case}')
    if not known or not reached:
        raise ValueError('Pass the records of the capture.py matrix and of the supplement cases')
    recorded = Counter(name.split('/')[0] + '/' for name in reached)
    machines = {*capture.DEFAULT_MACHINES, *(m for m in capture.MACHINES if on(reached, m))}
    if partly := [f for f in sorted(recorded) if on(index[f], machines) - reached.keys()]:
        print('Recorded in part:', *partly)
    picked = choose_lanes(reached, known)
    for family in recorded:
        if not any(name.startswith(family) for name in picked):
            picked[min(name for name in reached if name.startswith(family))] = 0
    lanes = dict(step=args.step, revision=args.revision, image=image(args.elf[0]),
                 functions=len(set().union(*reached.values()) - known),
                 recorded=dict(sorted(recorded.items())), families=families(index), cases=picked)
    if found := lane_problems(lanes, index, args.step):
        raise ValueError(f'Derived set is not usable: {found}')
    capture.save(args.out, lanes)
    print(f'{len(picked)} of {len(reached)} cases reach {lanes["functions"]} functions that none of '
          f'{runs["capture.py"]} capture.py cases executes')


# Recording

def build_plugin(identity, out):
    root = Path(identity['qemu']).parents[1]
    flags = ['-bundle', '-undefined', 'dynamic_lookup'] if platform.system() == 'Darwin' else ['-shared', '-fPIC']
    glib = shlex.split(subprocess.check_output(['pkg-config', '--cflags', 'glib-2.0'], text=True))
    subprocess.run(['cc', '-O2', *flags, '-I', str(root / 'include'), *glib, str(PLUGIN), '-o', str(out)], check=True)
    return out


def hook(plugin, runs=None):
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
                if runs is not None:
                    # A trace runner may remove its temporary check image before attach returns.
                    runs.append((image(Path(args[2]).resolve()), marks))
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
    lost = []
    for number, (hashes, marks) in enumerate(runs):
        if marks.exists():
            store(args.records, f'{args.label}+{number}', marks, image=hashes)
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
        hook(args.plugin)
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


# These two guards per machine run outside the frozen lane recording.
SD_LIST_GUARDS = {
    f'sd-list/{machine}-{mode}': f'sd_list_replay.py --machine {machine}{flag}'
    for machine in ('x3', 'x4')
    for mode, flag in (('cold', ''), ('sleep-menu', ' --sleep-menu'))
}


def planned(path, index):
    """Case names from select_cases.py output or a plain list."""
    from exercise import CASES
    from guard_pair import BARS
    known = set(CASES).union(BARS, SD_LIST_GUARDS, *index.values())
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
    names = planned(args.plan, index) if args.plan else on(set().union(*index.values()), args.machines)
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


# Changed source lines

HUNK = re.compile(r'@@ -\S+ \+(\d+)(?:,(\d+))? @@')


def changed_lines(parent, candidate, *, neighbors=True):
    """Lines of each file that the candidate commit adds or changes, optionally including neighbors of pure deletions."""
    text = subprocess.run(['git', '-c', 'core.quotePath=false', 'diff', '-U0', '--no-color', '--no-ext-diff', '--no-renames',
                           '--submodule=diff', '--src-prefix=a/', '--dst-prefix=b/', parent, candidate, '--'],
                          cwd=HERE.parents[1], check=True, capture_output=True).stdout.decode(errors='replace')
    found, path, left = {}, None, 0
    for line in text.splitlines():
        if left:  # Content of a hunk. It can look like a header.
            left -= line.startswith('+')
        elif line.startswith('Submodule ') and '(commits not present)' in line:
            raise ValueError(f'{line}: check out the submodule')
        elif line.startswith('+++ '):
            path = line[6:].rstrip('\t') if line.startswith('+++ b/') else None
        elif path and (match := HUNK.match(line)):
            start, left = int(match[1]), int(match[2] or 1)
            if left or neighbors:
                found.setdefault(path, set()).update(range(start, start + left) if left else (start, start + 1))
    return found


def section(elf, wanted):
    """Content of one section of a 32-bit little-endian ELF file."""
    data = Path(elf).read_bytes()
    if data[:6] != b'\x7fELF\1\1':
        raise ValueError(f'Not a 32-bit little-endian ELF file: {elf}')
    offset, = struct.unpack_from('<I', data, 32)
    size, count, names = struct.unpack_from('<3H', data, 46)
    rows = [struct.unpack_from('<10I', data, offset + size * i) for i in range(count)]
    for name, _, flags, _, start, length, *_ in rows:
        label = rows[names][4] + name
        if data[label:data.index(b'\0', label)] == wanted.encode():
            if flags & 0x800:
                raise ValueError(f'Compressed section {wanted}: {elf}')
            return data[start:start + length]
    raise ValueError(f'No {wanted} in {elf}')


def leb(data, at, signed=False):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value - (1 << shift) if signed and byte & 64 else value, at


def text_at(data, at):
    end = data.index(b'\0', at)
    return data[at:end].decode(errors='replace'), end + 1


def line_files(data, at, version, strings):
    """File names of a line program header, by file number."""
    if version < 5:
        folders = ['']
        while data[at]:
            name, at = text_at(data, at)
            folders.append(name)
        at, files = at + 1, {}
        while data[at]:
            name, at = text_at(data, at)
            folder, at = leb(data, at)
            for _ in range(2):  # time and size
                _, at = leb(data, at)
            files[len(files) + 1] = folders[folder], name
        return files
    tables = []
    for _ in range(2):  # folders, then files
        formats, count = [], data[at]
        at += 1
        for _ in range(count):
            content, at = leb(data, at)
            form, at = leb(data, at)
            formats.append((content, form))
        count, at = leb(data, at)
        rows = []
        for _ in range(count):
            row = {}
            for content, form in formats:
                if form == 0x08:  # string
                    row[content], at = text_at(data, at)
                elif form in (0x0e, 0x1f):  # strp, line_strp
                    row[content] = text_at(strings[form], struct.unpack_from('<I', data, at)[0])[0]
                    at += 4
                elif form == 0x0f:  # udata
                    row[content], at = leb(data, at)
                elif form in (0x0b, 0x05, 0x1e):  # data1, data2, data16
                    size = {0x0b: 1, 0x05: 2, 0x1e: 16}[form]
                    row[content], at = int.from_bytes(data[at:at + size], 'little'), at + size
                else:
                    raise ValueError(f'Unknown form {form:#x} in the line table')
            rows.append(row)
        tables.append(rows)
    folders, files = tables
    return {i: (folders[row.get(2, 0)][1], row[1]) for i, row in enumerate(files)}


def line_ranges(elf, lines):
    """Start, end, file and line of the code of these source lines.

    The table names the innermost line, so inlined code counts for every function that contains it.
    """
    data = section(elf, '.debug_line')
    strings = {0x0e: section(elf, '.debug_str'), 0x1f: b''}
    basenames = {path.rsplit('/', 1)[-1] for path in lines}

    def source(folder, name):
        """The repository path. Rust paths can start in rust/, C and C++ paths in the project folder."""
        if name.rsplit('/', 1)[-1] not in basenames:
            return None
        whole = os.path.normpath(name if name.startswith('/') else folder + '/' + name if folder else name)
        for path in lines:
            if whole in (path, path.removeprefix('rust/')) or whole.startswith('/') and whole.endswith('/' + path):
                return path

    found, unit, programs = set(), 0, 0
    while unit < len(data):
        length, version = struct.unpack_from('<IH', data, unit)
        if length >= 0xfffffff0 or version not in (2, 3, 4, 5):
            raise ValueError(f'Unknown line table at {unit:#x} in {elf}')
        end = unit + 4 + length
        at = unit + 6 + (2 if version >= 5 else 0)
        program = at + 4 + struct.unpack_from('<I', data, at)[0]
        at += 4
        step = data[at]
        at += 2 if version >= 4 else 1  # and the operations of an instruction, always one here
        base, width, first = struct.unpack_from('<xbBB', data, at)
        sizes = data[at + 4:at + 3 + first]
        if version >= 5 and not strings[0x1f]:
            strings[0x1f] = section(elf, '.debug_line_str')
        named = {i: path for i, (folder, name) in line_files(data, at + 3 + first, version, strings).items()
                 if (path := source(folder, name))}
        at, unit = program, end
        if not named:
            continue
        programs += 1
        address, file, line, previous = 0, 1, 1, None

        def row():
            """A line without an own instruction counts too: the compiler merged it into the next one."""
            nonlocal previous
            if previous and address >= previous[0]:
                path = named.get(previous[1])
                if path and previous[2] in lines[path]:
                    found.add((previous[0], max(address, previous[0] + 1), path, previous[2]))
            previous = address, file, line
        while at < end:
            code = data[at]
            at += 1
            if code >= first:
                address += (code - first) // width * step
                line += base + (code - first) % width
                row()
            elif code == 0:
                size, at = leb(data, at)
                if data[at] == 1:  # end of a sequence
                    row()
                    address, file, line, previous = 0, 1, 1, None
                elif data[at] == 2:
                    address, = struct.unpack_from('<I', data, at + 1)
                at += size
            elif code == 1:
                row()
            elif code == 2:
                value, at = leb(data, at)
                address += value * step
            elif code == 3:
                value, at = leb(data, at, signed=True)
                line += value
            elif code == 4:
                file, at = leb(data, at)
            elif code == 8:
                address += (255 - first) // width * step
            elif code == 9:
                address += struct.unpack_from('<H', data, at)[0]
                at += 2
            else:
                for _ in range(sizes[code - 1]):
                    _, at = leb(data, at)
    return found


def changed_functions(elf, table, lines):
    """Changed lines of each function in the table."""
    order = sorted(table)
    found = defaultdict(set)
    for start, end, path, line in line_ranges(elf, lines):
        i = max(bisect.bisect_right(order, start) - 1, 0)
        while i < len(order) and order[i] < end:
            if start < order[i] + table[order[i]][0]:
                found[order[i]].add((path, line))
            i += 1
    return dict(found)


def read_records(folders):
    rows = {}
    for folder in folders:
        for path in sorted(folder.glob('*.json')):
            row = json.loads(path.read_text())
            if not isinstance(row, dict) or not row.get('case'):
                raise ValueError(f'{path}: no coverage record')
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
    """The X3 cases alone reach the goals for all that X3 executes. X4 cases then add the rest."""
    data = {name: marks(row) for name, row in rows.items()}
    seconds = {name: row['seconds'] for name, row in rows.items()}
    executed = finder(table)
    by_function, function_count = compact({n: executed(d) for n, d in data.items()})
    by_block, block_count = compact({n: blocks(d) for n, d in data.items()})
    picked = []
    for names in (on(rows, capture.DEFAULT_MACHINES), rows):
        for items, repeats in ((by_function, REPEATS), (by_block, 1)):
            picked = cover({n: items[n] for n in items if n in names}, seconds, repeats, picked)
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
    default = len(on(core['cases'], capture.DEFAULT_MACHINES))
    print(f'{len(core["cases"])} of {len(names)} cases ({default} on X3), {len(unmeasured)} unmeasured. '
          f'{function_count} functions, '
          f'{block_count} blocks. {chosen:.0f} of {total:.0f} s = {100 * chosen / total:.1f} %')


# Changed functions that the selected cases do not execute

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


def function_names(table, changed):
    text = subprocess.run([tool('c++filt')], input='\n'.join(clean(table[a][1]) for a in sorted(changed)),
                          check=True, capture_output=True, text=True).stdout.splitlines()
    # Drop the crate hashes: they are long and change with the compiler.
    return {a: re.sub(r'\[[0-9a-f]{16}\]', '', name) for a, name in zip(sorted(changed), text)}


def parent_hits(table, changed, rows):
    """Keep addresses separate until the caller chooses how to group copies."""
    executed = finder(table)
    for row in rows:
        try:
            data = marks(row)
        except (KeyError, ValueError, TypeError, zlib.error) as error:
            raise ValueError(f'{row["case"]}: no coverage ({error})') from error
        if len(data) != (FLASH_SIZE + IRAM_SIZE) // BLOCK or not any(data):
            raise ValueError(f'{row["case"]}: no coverage')
        case = re.sub(r'\+\d+$', '', row['case'])
        yield case, executed(data) & changed.keys()


def before(args):
    """One witness per linked function, not a claim that a particular instruction ran."""
    if args.diff:
        base, sep, tip = args.diff.partition('..')
        if not (base and sep and tip) or tip.startswith('.') or '..' in tip:
            raise ValueError('Expected BASE..HEAD')
        # Reverse the diff for the parent line numbers. Insertions have no old lines.
        lines = changed_lines(tip, base, neighbors=False)
        if args.file:
            lines = {path: lines[path] for path in args.file if path in lines}
    else:
        if args.file:
            raise ValueError('--file filters --diff only')
        lines = defaultdict(set)
        for item in args.lines:
            match = re.fullmatch(r'(.+):([1-9]\d*)(?:-([1-9]\d*))?', item)
            if not match or int(match[2]) > int(match[3] or match[2]):
                raise ValueError(f'Expected FILE:FIRST[-LAST], got {item}')
            lines[match[1]].update(range(int(match[2]), int(match[3] or match[2]) + 1))
    if not lines:
        raise ValueError('No parent lines selected')

    digest = capture.sha(args.elf)
    records = read_records(args.records)
    runs = [row for row in records.values() if row.get('image', {}).get('firmware.elf') == digest]
    if not runs:
        raise ValueError('No record belongs to the parent image')
    print(f'{len(runs)} parent records, {len(records) - len(runs)} other records ignored', file=sys.stderr)
    table = functions(args.elf)
    changed = changed_functions(args.elf, table, lines)
    names = function_names(table, changed)
    first = {}
    for case, hits in parent_hits(table, changed, runs):
        for address in hits:
            first.setdefault(address, case)

    print('address\tfunction\tfile\tlines\tcase')
    unmapped = {path: numbers.copy() for path, numbers in lines.items()}
    for address, name in sorted(names.items()):
        by_file = defaultdict(list)
        for path, number in sorted(changed[address]):
            by_file[path].append(number)
            unmapped[path].discard(number)
        for path, numbers in by_file.items():
            print(hex(address), name, path, ','.join(map(str, numbers)), first.get(address, 'no case'), sep='\t')
    for path, numbers in sorted(unmapped.items()):
        if numbers:
            print('-', 'no function', path, ','.join(map(str, sorted(numbers))), '-', sep='\t')
    if args.require:
        missed = {names[a] for a in changed.keys() - first.keys()}
        _, unnamed, _ = judge(missed, set(), reasons(args.named) if args.named else {})
        return bool(unnamed)


def reach(args):
    """Report parent witnesses without changing the plan or the candidate-side gate."""
    images = {capture.sha(elf): elf for elf in args.elf}
    runs = defaultdict(list)
    for folder in args.records:
        if not any(folder.glob('*.json')):
            raise ValueError(f'{folder}: no coverage')
    for name, row in read_records(args.records).items():
        digest = (row.get('image') or {}).get('firmware.elf')
        if not row.get('marks') or not digest:
            raise ValueError(f'{name}: no coverage')
        if digest not in images:
            raise ValueError(f'No --elf for the image of {name}')
        runs[digest].append(row)

    # Reverse the diff so DWARF locations are in the recorded parent's source.
    lines = changed_lines(args.tip, args.parent)
    cases = {}
    for digest, elf in images.items():
        if not runs[digest]:
            raise ValueError(f'{elf}: no coverage')
        table = functions(elf)
        changed = changed_functions(elf, table, lines)
        names = function_names(table, changed)
        for name in names.values():
            cases.setdefault(name, set())
        for case, hits in parent_hits(table, changed, runs[digest]):
            for address in hits:
                cases[names[address]].add(case)

    print('status\tcase\tfunction')
    for name, witnesses in sorted(cases.items()):
        if not witnesses:
            print('not reached', '', name, sep='\t')
        for case in sorted(witnesses):
            print('reached', case, name, sep='\t')


def unreached(args):
    elf, *others = args.elf
    elf_image = capture.sha(elf)
    rows = read_records(args.records)
    used = [r for r in rows.values() if r['image']['firmware.elf'] == elf_image]
    if not used:
        raise ValueError('No record belongs to the candidate image')
    if args.plan:
        from select_cases import inventory
        plan = {n for n in planned(args.plan, inventory()) if '/' not in n}
        if absent := sorted(plan - {r['case'] for r in used}):
            raise ValueError(f'Planned cases without a record of the candidate: {absent}')
    lines = changed_lines(args.parent, args.candidate)
    table = functions(elf)
    changed = changed_functions(elf, table, lines)
    executed = finder(table)
    reached = set().union(*(executed(marks(row)) for row in used))
    # Lane cases can run on other images of the same commit. Those functions are found by name,
    # and only when each function of that name ran there.
    beside, elsewhere = 0, set()
    for other in others:
        rest = functions(other)
        other_image = capture.sha(other)
        runs = [r for r in rows.values() if r['image']['firmware.elf'] == other_image]
        if not runs:
            raise ValueError(f'No record belongs to {other}')
        ran = set().union(*map(finder(rest), map(marks, runs)))
        elsewhere |= {clean(rest[a][1]) for a in ran} - {clean(name) for a, (_, name) in rest.items() if a not in ran}
        beside += len(runs)
    reached |= {a for a in changed if clean(table[a][1]) in elsewhere}
    title = function_names(table, changed)
    names = reasons(args.named) if args.named else {}
    # One name can have several copies. It is reached when every changed copy is.
    lost = {title[a] for a in changed.keys() - reached}
    missing, unnamed, stale = judge(set(title.values()), set(title.values()) - lost, names)
    print(f'{len(used)} records of the candidate, {beside} of its other images, '
          f'{len(rows) - len(used) - beside} of unknown images ignored')
    print(f'{len(lines)} changed files, {len(set().union(*changed.values()))} changed lines with code in this image')
    print(f'{len(title)} functions with a changed line, {len(changed.keys() & reached)} executed, {len(missing)} names not executed')
    for pattern in names:
        print(f'[named] {sum(matches(n, pattern) for n in missing)} {pattern}: {names[pattern]}')
    print(f'[unnamed] {len(unnamed)}')
    where = defaultdict(set)
    for address, places in changed.items():
        where[title[address]] |= places
    for name in unnamed:
        print(name)
        for path in sorted({path for path, _ in where[name]}):
            print(f'  # {path}:{",".join(str(n) for p, n in sorted(where[name]) if p == path)}')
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
    c.add_argument('--plan', type=Path, help='select_cases.py output (default: every capture.py case of --machines)')
    c.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES,
                   help='machines of a recording without --plan')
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
    n = add('derive-lanes', derive_lanes, 'Derive the lane set from the records of supplement cases and of the matrix.')
    n.add_argument('records', type=Path, nargs='+', help='records of the capture.py matrix and of `attach --label CASE`')
    n.add_argument('--elf', type=Path, action='append', required=True, help='each recorded image, the ui_oracle image first')
    n.add_argument('--step', type=int, required=True)
    n.add_argument('--revision', required=True)
    n.add_argument('--out', type=Path, default=LANES)
    r = add('reach', reach, 'Report cases that ran changed functions on the parent and functions no case ran. '
            'Use AFTER/records from the previous step (record and attach) if that image is now the parent, '
            'or record the parent without --no-coverage. This report does not select cases or replace unreached.')
    r.add_argument('parent', help='commit of the recorded images')
    r.add_argument('tip', help='commit to compare with the parent')
    r.add_argument('records', type=Path, nargs='+', help='parent coverage folders only, including lane runs')
    r.add_argument('--elf', type=Path, action='append', required=True, help='repeat for every recorded parent image')
    b = add('before', before, 'Find one case per parent function holding selected source lines. '
            'No function means no linked code maps to the line, including files absent from the image.')
    b.add_argument('records', type=Path, nargs='+', help='coverage folders, filtered by ELF digest')
    b.add_argument('--elf', type=Path, required=True, help='recorded parent ELF')
    selection = b.add_mutually_exclusive_group(required=True)
    selection.add_argument('--lines', action='append', metavar='FILE:FIRST[-LAST]', help='repeat for more ranges')
    selection.add_argument('--diff', metavar='BASE..HEAD', help='lines removed or changed since BASE')
    b.add_argument('--file', action='append', help='restrict --diff to this repository path, repeatable')
    b.add_argument('--require', action='store_true', help='exit 1 for a function without a case or accepted name')
    b.add_argument('--named', type=Path, help='accepted PATTERN<TAB>REASON lines as for unreached')
    u = add('unreached', unreached, 'List functions with a changed source line that no recorded case executes.')
    u.add_argument('parent', help='parent commit')
    u.add_argument('candidate', help='commit of the candidate image')
    u.add_argument('records', type=Path, nargs='+')
    u.add_argument('--elf', type=Path, action='append', required=True,
                   help='firmware.elf of each recorded image of the candidate, the ui_oracle image first')
    u.add_argument('--plan', type=Path, help='require a record of each planned capture.py case')
    u.add_argument('--named', type=Path, help='lines of PATTERN<TAB>REASON for the hand-back')
    args = p.parse_args()
    if args.action == 'attach':
        args.command = args.command[args.command[:1] == ['--']:]
        if not args.command:
            p.error('attach needs a script')
    try:
        return args.run(args)
    except subprocess.CalledProcessError as error:
        p.exit(2, f'core_set.py: error: {error} {(error.stderr or b"")!r}\n')
    except (ValueError, OSError) as error:
        p.exit(2, f'core_set.py: error: {error}\n')


if __name__ == '__main__':
    sys.exit(main())
