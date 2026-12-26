#!/usr/bin/env python3
"""Paint a retained page again after its owner, its book or its memory is gone.

moved-book: the reader opens the next book from the end of a book, and the
finished book moves to /read. The loading popup lies over the list of next
books, which must be read again from the old folder. The panel must receive
the same bytes as without the move.

folder-read: as moved-book, but the finished book stays and its folder cannot
be read again. The loading popup must still show, over an empty background, and
the next book must open. The panel must get other bytes than with the folder.

options-copy: a book is opened from the options of a file. The kept copy of
these options cannot get its memory, so the loading popup shows over an empty
background. The rest is as in folder-read.

screenshot: the panel refuses the frame that shows the border around a saved
screenshot. The file must be saved with the same bytes, and the page must stay
as it was, without another refresh. The first case saves an image page from the
menu. The others press Power+Down over each other kind of kept screen: a list, a
book page, an open toolbar, a gray XTC page, a picture and a dictionary page.

second-sleep: the reader sleeps with a transparent picture over its open
toolbar. The page is painted once under the popup and again under the picture.
Outside the picture the panel must still show the page and the toolbar. It runs
on the UC8253 panel of X3 only.

Each case also runs with a seeded fault, which the judge must reject. The
debugger writes the refusals and the faults into the program in the emulator.
No device, account or public network is used. Use the ui_oracle build.
"""
import argparse
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / 'panel_reference')]
import capture  # noqa: E402
import fixtures  # noqa: E402
import picture_recovery as recovery  # noqa: E402
import reference  # noqa: E402

# Power+Down, with the keys of the emulated board. Both C3 machines have the same ones.
CHORD = [f'hmp:qom-set /machine/x3-keys {key} {down}'
         for down, keys in (('true', ('power', 'down')), ('false', ('down', 'power'))) for key in keys]
CHORD.insert(2, 'wait:0.7')
# case: (group in screens.json, screens to open, extra fixture, settings, runs besides the seeded one)
CASES = {
    'moved-book': ('end-book-next', 2, '', {}, ('plain', 'moved')),
    'folder-read': ('end-book-next', 2, '', {}, ('plain', 'unread')),
    'options-copy': ('files-open', 2, '', {}, ('plain', 'refused')),
    'screenshot': ('menu-screenshot', 2, '', {}, ('plain', 'refused')),
    'second-sleep': ('toolbar', 2, '+overlay', {'sleepScreen': 7}, ('plain',)),
}
# Each other kind of kept screen: the group and the screens to open.
KEPT = {'list': ('library', 1), 'page': ('toolbar', 1), 'toolbar': ('toolbar', 2), 'gray': ('xtc-gray', 1),
        'picture': ('image', 1), 'dictionary': ('dictionary', 2)}
CASES.update({f'screenshot-{kind}': (group, count, '', {}, ('plain', 'refused')) for kind, (group, count) in KEPT.items()})
MACHINES = {'second-sleep': ['x3']}
TRIGGERS = {
    'moved-book': ['press:confirm', 'wait:5', 'wait-quiet:2'],
    'folder-read': ['press:confirm', 'wait:5', 'wait-quiet:2'],
    'options-copy': ['press:confirm', 'wait:6', 'wait-quiet:2'],
    'screenshot': ['press:confirm', 'wait:6', 'wait-quiet:2'],
    'second-sleep': ['press:power:1600', 'wait-log:Entering deep sleep', 'wait-quiet:2'],
}
TRIGGERS.update({f'screenshot-{kind}': [*CHORD, 'wait:6', 'wait-quiet:2'] for kind in KEPT})
PAGE = 'screenshot-image-page'  # The first screen of menu-screenshot, below its menu.
READ_LABELS = 'xp_ffi::library::next::read_labels'
COPY_OPTIONS = 'xp_option_copy'
FEEDBACK = 'xp_ffi::app::screenshot::feedback'
# A far call is auipc and jalr. The jalr alone is replaced: ra is free there.
INSTALL_CALL = r'^jalr?\b.*<xp_native_screen_replace_pending>'
PREPARE_PAGE = 'xp_toolbar_prepare'
RELEASE_PAGE = 'xp_toolbar_release_pixels'
# DetachedRows::reset in render/actions.rs, which the compiler may copy into its callers: release the
# owner at 4 with the operations at 8, then clear both.
RESET_PAGE = '''
 addi sp,sp,-16
 sw ra,12(sp)
 sw s0,8(sp)
 mv s0,a0
 lw a0,8(a0)
 beqz a0,1f
 lw a1,4(a0)
 lw a0,4(s0)
 jalr a1
1: sw zero,4(s0)
 sw zero,8(s0)
 lw ra,12(sp)
 lw s0,8(sp)
 addi sp,sp,16
 ret
'''
RETURN_ERROR = bytes.fromhex('7d558280')  # li a0,-1 and ret
RETURN_NOTHING = bytes.fromhex('01458280')  # li a0,0 and ret: no copy
REFUSE = bytes.fromhex('01450100')  # li a0,0 and nop, in place of a call
IGNORE = bytes.fromhex('05450100')  # li a0,1 and nop: the refusal is lost
PICTURE = (96, 128)  # sleep-overlay.bmp, in the middle of the panel
# What the judge must say about the seeded run. Any other reason would hide a broken case.
SEEDED = {'moved-book': 'the panel bytes differ', 'folder-read': 'the panel bytes are those',
          'options-copy': 'the panel bytes are those', 'second-sleep': 'the last picture lost the page',
          **{case: 'refreshes [' for case in CASES if case.startswith('screenshot')}}
CRASH = re.compile(r'assert|Guru|abort')


def find(table, name):
    """The address of a C symbol, or of the one C++ or Rust function whose signature starts with name."""
    places = {place for symbol, (place, _) in table.items() if symbol == name or symbol.startswith(name)}
    if len(places) != 1:
        raise RuntimeError(f'{name}: found {len(places)} functions, expected one')
    return places.pop()


def listing(elf, start, size):
    """[(address, bytes in the instruction, instruction text)]"""
    text = subprocess.run([recovery.tool('objdump'), '-dC', f'--start-address={start:#x}',
                           f'--stop-address={start + size:#x}', str(elf)],
                          check=True, capture_output=True, text=True).stdout
    return [(int(at, 16), len(code) // 2, ' '.join(rest.split()))
            for at, code, rest in re.findall(r'^\s*([0-9a-f]+):\t([0-9a-f]+)\s+(.*)$', text, re.M)]


def only(rows, pattern, where):
    """The one instruction that matches. Another count means that this script needs a review."""
    found = [row for row in rows if re.search(pattern, row[2])]
    if len(found) != 1 or found[0][1] != 4:
        raise RuntimeError(f'{where}: found {found}, expected one instruction of 4 bytes for {pattern}')
    return found[0][0]


def patches(elf, case, mode):
    """{address: bytes} for one run."""
    # The seeded fault of folder-read and options-copy is a refusal that does not happen.
    if mode == 'plain' or (case, mode) in (('moved-book', 'moved'), ('folder-read', 'seeded'),
                                           ('options-copy', 'seeded')):
        return {}
    table = recovery.functions(elf)
    if case in ('moved-book', 'folder-read'):
        # Paired runs can straddle the move out of NextBookFinder.
        labels = READ_LABELS if any(name.startswith(READ_LABELS) for name in table) else 'NextBookFinder::readNextLabels('
        return {find(table, labels): RETURN_ERROR}
    if case == 'options-copy':
        return {find(table, COPY_OPTIONS): RETURN_NOTHING}
    if case.startswith('screenshot'):
        start = find(table, FEEDBACK)
        size = next(size for place, size in table.values() if place == start)
        rows = listing(elf, start, size)
        # The panel never gets the frame. The fault loses that answer.
        return {only(rows, INSTALL_CALL, FEEDBACK): REFUSE if mode == 'refused' else IGNORE}
    # Drop the page where only its pixels should go. The popup already has its page then, so the
    # fault can show in the second picture only. Both functions take the page as their argument.
    prepare, release = table[PREPARE_PAGE][0], table[RELEASE_PAGE][0]
    only(listing(elf, prepare, table[PREPARE_PAGE][1]), r'^j\b.*DetachedRows>::prepare>', PREPARE_PAGE)
    fields = [row[2].split()[1] for row in listing(elf, release, table[RELEASE_PAGE][1]) if '(a0)' in row[2]]
    if fields != ['a1,8(a0)', 'a0,4(a0)']:
        raise RuntimeError(f'Review the fields of the kept page: {fields}')
    cave, room = table[recovery.UNUSED]
    body = recovery.assemble(RESET_PAGE, cave)
    if len(body) > room:
        raise RuntimeError(f'The patch does not fit: {len(body)} of {room} bytes')
    hop = recovery.assemble(f' .option norvc\n lui t1,%hi({cave:#x})\n jr %lo({cave:#x})(t1)\n', release)
    if len(hop) > table[RELEASE_PAGE][1]:
        raise RuntimeError(f'The patch does not fit: {len(hop)} of {table[RELEASE_PAGE][1]} bytes')
    return {cave: body, release: hop}


def screens_of(case, suite):
    group_id, count, extra, settings, _ = CASES[case]
    group, = (group for group in suite['groups'] if group['id'] == group_id)
    return dict(group, screens=group['screens'][:count], fixture=group['fixture'] + extra,
                settings=dict(group['settings'], **settings))


def steps(case, group, machine):
    """The debugger works between the mark and the next press."""
    return [*capture.steps_for(group, machine), 'shot:before', 'mark:ready', 'wait:3', *TRIGGERS[case],
            'shot:end', 'mark:end', 'heap:end']


def run(args, identity, case, machine, mode, group=None, found=None):
    """screenshot_rows.py gives its own screens and patches."""
    out = args.out / f'{case}-{machine}-{mode}'
    out.mkdir()
    suite = json.loads((HERE / 'screens.json').read_text())
    group = group or screens_of(case, suite)
    settings = dict(suite['settings'], **{'orientation': 0, 'screenInverted': 0, **group['settings']})
    if case == 'moved-book' and mode != 'plain':
        settings['moveFinishedToReadFolder'] = 1
    capture.save(out / 'settings.json', settings)
    capture.save(out / 'state.json', {'showBootScreen': True})
    assets = fixtures.prepare(out, group['fixture'])
    assets += [(out / name, '/.crosspoint') for name in ('settings.json', 'state.json')]
    script = out / 'steps.txt'
    script.write_text('\n'.join(steps(case, group, machine)) + '\n')
    cmd = [identity['cli'], 'run', str(args.build), '--machine', machine, '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--out', str(out / 'run'), '--script', str(script),
           '--qemu-arg=-plugin', f"--qemu-arg={identity['wire_plugin']},out={out / 'wire'}"]
    for path, target in assets:
        cmd += ['--put', f'{path}={target}']
    if found is None:
        found = patches(args.build / 'firmware.elf', case, mode)
    with tempfile.TemporaryDirectory(prefix='ui-oracle-gdb-') as temporary, \
            (out / 'stdout.jsonl').open('w') as stdout, (out / 'stderr.log').open('w') as stderr:
        socket = Path(temporary) / 'qemu.sock'
        if found:
            commands = out / 'patch.gdb'
            # Loading the program takes seconds, so wait for the mark after it.
            commands.write_text(f'''set pagination off
set confirm off
set remotetimeout 30
file {args.build / 'firmware.elf'}
python
import time
while '"ready"' not in open({str(stdout.name)!r}).read():
    time.sleep(0.005)
end
target remote {socket}
{recovery.debugger(found)}''')
            cmd += ['--qemu-arg=-gdb', f'--qemu-arg=unix:{socket},server=on,wait=off']
        with subprocess.Popen(cmd, stdout=stdout, stderr=stderr) as process:
            try:
                if found:
                    with (out / 'gdb.log').open('w') as log:
                        subprocess.run([str(args.gdb), '--batch', '-x', str(commands)],
                                       stdout=log, stderr=log, timeout=120, check=True)
                # A crashed guest ends the script early. The judge reports it.
                process.wait(timeout=180)
            except BaseException:
                process.terminate()
                process.wait(timeout=20)
                raise
    result = observe(out, identity['cli'], case, machine)
    capture.save(out / 'result.json', result)
    (out / 'run/card.img').unlink(missing_ok=True)
    return result


def observe(out, cli, case, machine):
    rows = capture.records(out / 'run/run.jsonl')
    console = capture.records(out / 'run/console.jsonl')
    ready = next(row['t'] for row in rows if row.get('step') == 'mark' and row['name'] == 'ready')
    later = [row['line'] for row in capture.refresh_rows(console) if row['t'] > ready]
    try:
        frames, _, _ = reference.wire(out / 'wire', 0x12 if machine == 'x3' else 0x20)
        wire = hashlib.sha256('\n'.join(frames).encode()).hexdigest()
    except (OSError, ValueError) as error:  # A crash can cut the recording.
        wire = str(error)
    result = dict(
        shots={row['name']: row['pixels_sha256'] for row in rows if row.get('step') == 'shot'},
        activities={row['name']: capture.activity_at(console, row['t']) for row in rows if row.get('step') == 'shot'},
        heap=[(row['free'], row['min_free'], row['largest']) for row in rows if row.get('step') == 'heap'],
        refreshes=[match[0] for line in later if (match := re.search(r'\[EPD\] display\w+.*', line))],
        boots=sum('Entering activity: Boot' in row['line'] for row in console),
        crash=[line for line in later if CRASH.search(line)],
        moved=any('Moving finished epub: ' in line for line in later), wire_sha256=wire)
    if case.startswith('screenshot'):
        result['files'] = saved(out, cli, later)
    if case == 'second-sleep' and 'end' in result['shots']:
        result['kept'] = page_kept(out / 'run/shots/before.png', out / 'run/shots/end.png')
    return result


def saved(out, cli, lines):
    """The digest of each screenshot file that the firmware reported."""
    found = []
    for path in re.findall(r'Screenshot saved to (\S+)', '\n'.join(lines)):
        copy = out / Path(path).name
        subprocess.run([cli, 'sd', 'get', out / 'run/card.img', path, copy], check=True, stdout=subprocess.DEVNULL)
        found.append(hashlib.sha256(copy.read_bytes()).hexdigest())
    return found


def page_kept(before, after):
    """Is the screen outside the sleep picture still the page, and is there a picture in the middle?

    The emulated X4 panel shows the gray sleep picture with black and white exchanged.
    """
    from PIL import Image, ImageChops
    with Image.open(before) as first, Image.open(after) as second:
        page, slept = (image.convert('L').point(lambda v: 255 * (v >= 128)) for image in (first, second))
    left, top = ((full - part) // 2 for full, part in zip(page.size, PICTURE))
    box = (left, top, left + PICTURE[0], top + PICTURE[1])
    pictures = [image.crop(box).tobytes() for image in (page, slept)]
    for image in (page, slept):
        image.paste(0, box)
    different = ImageChops.difference(page, slept)
    outside = page.size[0] * page.size[1] - PICTURE[0] * PICTURE[1]
    return different.histogram()[255] in (0, outside) and pictures[0] != pictures[1]


def judge(case, plain, result):
    """The reasons why this run did not paint the retained page again."""
    bad = list(result['crash'])
    if result['boots'] != 1:
        bad.append(f"{result['boots']} boots")
    if not {'before', 'end'} <= set(result['shots']):
        return bad + ['the run has no last picture']
    if case == 'second-sleep':
        if result['activities']['end'] != 'Sleep':
            bad.append(f"the last screen is {result['activities']['end']}")
        if len(result['refreshes']) != 2:
            bad.append(f"refreshes {result['refreshes']}, expected the popup and the picture")
        if not result.get('kept'):
            bad.append('the last picture lost the page or the toolbar')
        return bad
    if result['shots']['before'] != plain['shots']['before']:
        bad.append('the screens differ before the case starts')
    if result['activities'] != plain['activities']:
        bad.append(f"screens {result['activities']}, expected {plain['activities']}")
    if case == 'moved-book':
        if not result['moved'] or plain['moved']:
            bad.append('the wrong run moved the finished book')
        for key, name in (('refreshes', 'refreshes'), ('wire_sha256', 'panel bytes')):
            if result[key] != plain[key]:
                bad.append(f'the {name} differ from the run without the move')
        if result['shots']['end'] != plain['shots']['end']:
            bad.append('the last picture differs from the run without the move')
        return bad
    if case in ('folder-read', 'options-copy'):
        for key, name in (('refreshes', 'refreshes'), ('shots', 'pictures')):
            if result[key] != plain[key]:
                bad.append(f'the {name} differ from the run without the refusal')
        if result['wire_sha256'] == plain['wire_sha256']:
            bad.append('the panel bytes are those of the run without the refusal')
        return bad
    if len(result['files']) != 1 or result['files'] != plain['files']:
        bad.append(f"screenshot files {result['files']}, expected {plain['files']}")
    if result['shots']['end'] != result['shots'][PAGE if case == 'screenshot' else 'before']:
        bad.append('the last picture is not the page that the screenshot shows')
    # The border and the page without it are the last two refreshes of the plain run.
    if result['refreshes'] != plain['refreshes'][:-2]:
        bad.append(f"refreshes {result['refreshes']}, expected {plain['refreshes'][:-2]}")
    return bad


def cases(machines, names=CASES):
    for case in names:
        for machine in machines:
            if machine in MACHINES.get(case, [machine]):
                for mode in (*CASES[case][4], 'seeded'):
                    yield case, machine, mode


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES)
    p.add_argument('--cases', nargs='+', choices=list(CASES), default=list(CASES))
    p.add_argument('--jobs', type=int, default=1, help='emulators at the same time; hold one slot for each')
    p.add_argument('--gdb', type=Path,
                   default=Path.home() / '.platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb')
    args = p.parse_args()
    args.build, args.out = args.build.resolve(), args.out.resolve()
    identity = json.loads(args.emulator_identity.read_text())
    for key in ('cli', 'qemu', 'wire_plugin'):
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    args.out.mkdir(parents=True, exist_ok=False)
    failed = 0
    with ThreadPoolExecutor(args.jobs) as pool:
        runs = {case: pool.submit(run, args, identity, *case) for case in cases(args.machines, args.cases)}
        for (case, machine, mode), future in runs.items():
            plain = runs[case, machine, 'plain'].result()
            if mode == 'plain' and case != 'second-sleep':
                continue
            bad = judge(case, plain, future.result())
            passed = any(SEEDED[case] in line for line in bad) if mode == 'seeded' else not bad
            failed += not passed
            note = 'seeded fault ' + ('rejected' if passed else 'NOT rejected') if mode == 'seeded' else mode
            print('PASS' if passed else 'FAIL', case, machine, note, *bad, sep=' | ', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
