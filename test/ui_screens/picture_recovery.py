#!/usr/bin/env python3
"""Select words on a page whose picture files are gone from the card.

The reader paints a page with a JPEG, PNG or GIF picture. Then the debugger
makes the pixel cache (`cache`), or the cache and the extracted picture
(`file`), look missing to every later open, and the case selects a word, looks
it up and moves on. The dictionary screens must then decode the picture again,
from its file or from the book, and look the same as with all files present.

Each case also runs with a seeded fault: the recovery refuses the decoded
bytes. The judge must reject that run, or the case proves nothing. One build
is enough, because the run with all files present is the reference.

The `interlaced` case needs no debugger. The reader cannot decode that GIF, so
it never has a pixel cache, and every screen must show the empty frame.

No device, account or public network is used. Use the ui_oracle build.
"""
import argparse
import json
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from io import BytesIO
from pathlib import Path

import capture
import fixtures

# format: (page of test_mixed_images.epub, name in the decoder's log line)
FORMATS = {'jpeg': (1, 'JPEG'), 'png': (2, 'PNG'), 'gif': (2, 'GIF')}
UNREADABLE = 'interlaced'
# The part of a path that makes an open fail.
MISSING = {'cache': '.px2', 'file': 'img_'}
SHOTS = ('page', 'select', 'lookup', 'next')
PICTURE = 'OEBPS/images/png_format.png'
OPEN = 'HalStorage::openPagePicture(char const*, char const*, HalFile&)'
# Only bookmarks use this function, and no case saves one.
UNUSED = 'HalStorage::writeFileAtomic(char const*, unsigned char const*, unsigned int)'
WRITE = '<xp_ffi::page_render::images::resident::recovery::Output>::write'
# Instructions that can move to another address.
MOVABLE = {'addi', 'sw', 'mv', 'li'}
READBACK = 'Cache stream started: readback'


def tool(name):
    name = 'riscv32-esp-elf-' + name
    return shutil.which(name) or str(Path.home() / '.platformio/packages/toolchain-riscv32-esp/bin' / name)


def gif_picture(files, interlaced=False):
    """Store the PNG picture of the book as a GIF of the same size."""
    from PIL import Image
    data = BytesIO()
    with Image.open(BytesIO(files.pop(PICTURE))) as image:
        image.convert('L').save(data, 'GIF', interlace=interlaced)
    files['OEBPS/images/gif_format.gif'] = data.getvalue()
    for name in ('OEBPS/chapter3.xhtml', 'OEBPS/content.opf'):
        files[name] = files[name].replace(b'png_format.png', b'gif_format.gif').replace(b'image/png', b'image/gif')


def steps(kind):
    """The mark lets the debugger act between the painted page and the first press."""
    turn = ['press:right', 'wait-log:Rendered page in', 'wait-quiet:2']
    lines = ['wait-log:Exiting activity: Boot', 'wait-log:' + capture.LOW_POWER, 'wait-quiet:1',
             'press:confirm', 'press:confirm', 'wait-log:Page render', 'wait-quiet:2',
             *turn * FORMATS.get(kind, FORMATS['gif'])[0], 'shot:page', 'mark:painted', 'wait:3']
    for name, presses in (('select', ['confirm', *['down'] * 4, 'confirm']),
                          ('lookup', ['confirm', 'confirm']), ('next', ['right'])):
        lines += ['press:' + press for press in presses] + ['wait-quiet:2', 'shot:' + name]
    return lines + ['mark:end', 'heap:end']


def assemble(text, address):
    with tempfile.TemporaryDirectory(prefix='picture-recovery-') as temporary:
        root = Path(temporary)
        (root / 'a.s').write_text('.option norelax\n.globl _start\n_start:\n' + text)
        for command in ([tool('as'), '-march=rv32imc', '-o', 'a.o', 'a.s'],
                        [tool('ld'), '-m', 'elf32lriscv', '--no-relax', f'-Ttext={address:#x}', '-o', 'a.elf', 'a.o'],
                        [tool('objcopy'), '-O', 'binary', '-j', '.text', 'a.elf', 'a.bin']):
            subprocess.run(command, cwd=root, check=True)
        return (root / 'a.bin').read_bytes()


def functions(elf):
    text = subprocess.run([tool('nm'), '-CS', '--defined-only', str(elf)],
                          check=True, capture_output=True, text=True).stdout
    rows = (line.split(None, 3) for line in text.splitlines())
    return {row[3]: (int(row[0], 16), int(row[1], 16)) for row in rows if len(row) == 4 and row[2] in 'tTwW'}


def missing_files(elf, needle, table):
    """Patches {address: bytes}: an open whose path holds `needle` gets the rest of that path only.

    The card has no such file, so the real open fails as it does for a deleted file.
    """
    start, _ = table[OPEN]
    cave, room = table[UNUSED]
    listing = subprocess.run([tool('objdump'), '-d', '--no-show-raw-insn', f'--start-address={start:#x}',
                              f'--stop-address={start + 4:#x}', str(elf)],
                             check=True, capture_output=True, text=True).stdout
    moved = re.findall(r'^\s*[0-9a-f]+:\s+(\S+)', listing, re.M)
    if not moved or not set(moved) <= MOVABLE:
        raise RuntimeError(f'Review the first instructions of openPagePicture: {moved}')
    dump = subprocess.run([tool('objdump'), '-s', f'--start-address={start:#x}', f'--stop-address={start + 4:#x}',
                           str(elf)], check=True, capture_output=True, text=True).stdout
    original = bytes.fromhex(re.search(rf'^\s*{start:x} ((?:[0-9a-f]+ )+)', dump, re.M)[1])
    compare = ''.join(f' lbu t0,{i}(t1)\n li t2,{ord(c)}\n bne t0,t2,2f\n' for i, c in enumerate(needle))
    body = assemble(f''' mv t1,a2
1: lbu t0,0(t1)
 beqz t0,3f
{compare} mv a2,t1
 j 3f
2: addi t1,t1,1
 j 1b
3: .4byte {int.from_bytes(original, 'little'):#x}
 .option norvc
 j {start + 4:#x}
''', cave)
    hop = assemble(f' .option norvc\n j {cave:#x}\n', start)
    if len(body) > room or len(hop) != 4:
        raise RuntimeError(f'The patch does not fit: {len(body)} of {room} bytes')
    return {cave: body, start: hop}


def patches(elf, mode, seeded):
    table = functions(elf)
    found = missing_files(elf, MISSING[mode], table)
    if seeded:
        found[table[WRITE][0]] = bytes.fromhex('01458280')  # li a0,0 and ret
    return found


def debugger(found):
    """GDB commands that write each patch and read it back."""
    text = 'set language c\n'
    for address, data in found.items():
        data += b'\0' * (len(data) % 2)
        for i in range(0, len(data), 2):
            place, value = f'*(unsigned short *){address + i:#x}', int.from_bytes(data[i:i + 2], 'little')
            text += f'set {place} = {value:#x}\nif {place} != {value:#x}\n    quit 1\nend\n'
    return text + 'echo Files are missing now\\n\ndetach\nquit\n'


def run(args, identity, kind, machine, mode, seeded=False):
    name = '-'.join([kind, machine, mode] + ['seeded'] * seeded)
    case = args.out / name
    case.mkdir()
    suite = json.loads((capture.HERE / 'screens.json').read_text())
    settings = dict(suite['settings'], orientation=0, screenInverted=0, dictionaryName='Oracle')
    capture.save(case / 'settings.json', settings)
    capture.save(case / 'state.json', {'showBootScreen': True})
    assets = fixtures.prepare(case, 'reader+book:test_mixed_images')
    if kind in ('gif', UNREADABLE):
        book, = (path for path, _ in assets if path.suffix == '.epub')
        fixtures.edit_epub(book, lambda files: gif_picture(files, kind == UNREADABLE))
    assets += [(case / name, '/.crosspoint') for name in ('settings.json', 'state.json')]
    script = case / 'steps.txt'
    script.write_text('\n'.join(steps(kind)) + '\n')
    cmd = [identity['cli'], 'run', str(args.build), '--machine', machine, '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--out', str(case / 'run'), '--script', str(script)]
    for path, target in assets:
        cmd += ['--put', f'{path}={target}']
    with tempfile.TemporaryDirectory(prefix='ui-oracle-gdb-') as temporary, \
            (case / 'stdout.jsonl').open('w') as stdout, (case / 'stderr.log').open('w') as stderr:
        socket = Path(temporary) / 'qemu.sock'
        if mode != 'plain':
            commands = case / 'missing.gdb'
            # Loading the program takes seconds, so wait for the mark after it.
            commands.write_text(f'''set pagination off
set confirm off
set remotetimeout 30
file {args.build / 'firmware.elf'}
python
import time
while '"painted"' not in open({str(stdout.name)!r}).read():
    time.sleep(0.005)
end
target remote {socket}
{debugger(patches(args.build / 'firmware.elf', mode, seeded))}''')
            cmd += ['--qemu-arg=-gdb', f'--qemu-arg=unix:{socket},server=on,wait=off']
        with subprocess.Popen(cmd, stdout=stdout, stderr=stderr) as process:
            try:
                if mode != 'plain':
                    with (case / 'gdb.log').open('w') as log:
                        subprocess.run([str(args.gdb), '--batch', '-x', str(commands)],
                                       stdout=log, stderr=log, timeout=120, check=True)
                # A crashed guest ends the script early. The judge reports it.
                process.wait(timeout=180)
            except BaseException:
                process.terminate()
                process.wait(timeout=20)
                raise
    result = observe(capture.records(case / 'run/run.jsonl'), capture.records(case / 'run/console.jsonl'))
    if kind == UNREADABLE:
        result['frames'] = frames(case / 'run/shots', capture.records(case / 'run/console.jsonl'))
    capture.save(case / 'result.json', result)
    return result


def observe(rows, console):
    painted = next(row['t'] for row in rows if row.get('step') == 'mark' and row['name'] == 'painted')
    shots = [row for row in rows if row.get('step') == 'shot']
    return dict(shots={row['name']: row['pixels_sha256'] for row in shots},
                activities={row['name']: capture.activity_at(console, row['t']) for row in shots},
                heap=[(row['free'], row['min_free'], row['largest']) for row in rows if row.get('step') == 'heap'],
                refreshes=[match[0] for row in capture.refresh_rows(console)
                           if (match := re.search(r'\[EPD\] display\w+.*', row['line']))],
                boots=sum('Entering activity: Boot' in row['line'] for row in console),
                log=[row['line'] for row in console if row['t'] > painted and
                     re.search(r'\[(IMG|JPG|PNG|GIF)\]|assert|Guru|abort', row['line'])])


def frames(shots, console):
    """For each picture: does the place of the image hold a one-pixel frame and nothing else?"""
    from PIL import Image
    place = [match for row in console
             if (match := re.search(r'Rendering image at (\d+),(\d+): .*\((\d+)x(\d+)\)', row['line']))]
    if not place:
        raise RuntimeError('No image was painted')
    x, y, width, height = map(int, place[-1].groups())
    found = {}
    for path in sorted(shots.glob('*.png')):
        with Image.open(path) as image:
            dark = image.convert('L').crop((x, y, x + width, y + height)).point(lambda v: 255 * (v < 128))
        inner = dark.crop((1, 1, width - 1, height - 1))
        found[path.stem] = inner.getbbox() is None and dark.histogram()[255] == 2 * (width + height) - 4
    return found


def judge_unreadable(result):
    bad = [line for line in result['log'] if re.search(r'assert|Guru|abort', line)]
    if result['boots'] != 1:
        bad.append(f"{result['boots']} boots")
    expected = dict.fromkeys(SHOTS, 'ClipSelection') | {'page': 'EpubReader'}
    if result['activities'] != expected:
        bad.append(f"screens {result['activities']}, expected {expected}")
    bad += [f'{name} shows no empty frame' for name in SHOTS if not result['frames'].get(name)]
    if not any("Unsupported feature 'interlaced GIF'" in line for line in result['log']):
        bad.append('the dictionary screens did not try the picture')
    return bad


def judge(kind, mode, plain, result):
    """The reasons why this run is not a recovered picture."""
    log = result['log']
    bad = [line for line in log if re.search(r'assert|Guru|abort|Cache write error', line)]
    if result['boots'] != 1:
        bad.append(f"{result['boots']} boots")
    for name in SHOTS:
        if name not in result['shots']:
            bad.append(f'no picture of {name}')
        elif result['shots'][name] != plain['shots'][name]:
            bad.append(f'{name} differs from the run with all files')
    if result['activities'] != plain['activities']:
        bad.append(f"screens {result['activities']}, expected {plain['activities']}")
    if result['refreshes'] != plain['refreshes']:
        bad.append('the refreshes differ from the run with all files')
    # The recovery must have run, for the right reason and with the right decoder.
    if not any(re.search(r'Failed to open file for reading: \S*\.px2', line) for line in log):
        bad.append('the pixel cache was not missing')
    lost = any(re.search(r'Failed to open file for reading: \S*\.(jpg|png|gif)', line) for line in log)
    if lost != (mode == 'file'):
        bad.append('the picture file was ' + ('missing' if lost else 'not missing'))
    if not any(f'Decoding {FORMATS[kind][1]}' in line for line in log):
        bad.append('the picture was not decoded again')
    if not any(READBACK in line for line in log):
        bad.append('no picture was read back into memory')
    return bad


def check_plain(kind, result):
    """The reference must show the picture from its cache."""
    expected = dict.fromkeys(SHOTS, 'ClipSelection') | {'page': 'EpubReader'}
    if result['activities'] != expected or result['boots'] != 1:
        raise RuntimeError(f"{kind}: screens {result['activities']}, {result['boots']} boots")
    if any(READBACK in line or 'Failed to open' in line for line in result['log']):
        raise RuntimeError(f'{kind}: the reference lost its picture files')


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES)
    p.add_argument('--formats', nargs='+', choices=[*FORMATS, UNREADABLE],
                   default=[*FORMATS, UNREADABLE])
    p.add_argument('--modes', nargs='+', choices=list(MISSING), default=list(MISSING))
    p.add_argument('--jobs', type=int, default=1, help='emulators at the same time; hold one slot for each')
    p.add_argument('--gdb', type=Path,
                   default=Path.home() / '.platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb')
    args = p.parse_args()
    args.build, args.out = args.build.resolve(), args.out.resolve()
    identity = json.loads(args.emulator_identity.read_text())
    for key in ('cli', 'qemu'):
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    args.out.mkdir(parents=True, exist_ok=False)
    pairs = [(kind, machine) for kind in args.formats for machine in args.machines]
    failed = 0
    with ThreadPoolExecutor(args.jobs) as pool:
        start = lambda *case: pool.submit(run, args, identity, *case)
        plain = {pair: start(*pair, 'plain') for pair in pairs}
        lost = {(*pair, mode, seeded): start(*pair, mode, seeded)
                for pair in pairs if pair[0] != UNREADABLE for mode in args.modes for seeded in (False, True)}
        for kind, machine in pairs:
            if kind != UNREADABLE:
                check_plain(kind, plain[kind, machine].result())
                continue
            bad = judge_unreadable(plain[kind, machine].result())
            failed += bool(bad)
            print('FAIL' if bad else 'PASS', kind, machine, *bad, sep=' | ', flush=True)
        for (kind, machine, mode, seeded), future in lost.items():
            bad = judge(kind, mode, plain[kind, machine].result(), future.result())
            if seeded:
                # The fault must show in the picture, not only in the log.
                passed = any('select differs' in line for line in bad)
                note = 'seeded fault rejected' if passed else 'the seeded run shows no wrong picture'
            else:
                passed, note = not bad, 'recovered' if not bad else 'not recovered'
            failed += not passed
            print('PASS' if passed else 'FAIL', kind, machine, mode, note, *([] if passed else bad),
                  sep=' | ', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
