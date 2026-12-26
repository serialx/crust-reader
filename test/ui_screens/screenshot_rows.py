#!/usr/bin/env python3
"""Save a screenshot of each dictionary screen in every orientation.

The rows of a definition, a word selection and a footnote selection can be read
only in whole bands of 80 rows. A landscape file starts at the other end on one
side, and the 528 rows of X3 do not divide by 80. Power+Down must still save a
file that equals the screen, then show the border and the screen again.

plain: the file is made with the normal scratch.
tight: the scratch for the file rows gets no memory, so the smaller one of 64
rows is used.
refused: that one gets no memory either. No file may appear, the log must say
so, and the screen must stay without another refresh.

The debugger makes the allocations fail in the emulator. No device, account or
public network is used. Use the ui_oracle build.
"""
import argparse
import json
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import capture
import picture_recovery as recovery
import presentation_faults as faults

CASE = 'screenshot-dictionary'  # The steps and the observed values of this case.
# kind: (group in screens.json, screens to open, activity, orientations)
KINDS = {'definition': ('dictionary', 2, 'DictionaryDefinition', (0, 1, 2, 3)),
         'words': ('dictionary', 1, 'ClipSelection', (1, 3)),
         'footnote': ('footnotes', 1, 'EpubReaderFootnoteSelect', (1, 3))}
MODES = ('plain', 'tight')
PREPARE = 'screenshot::File::prepare('
# prepare() allocates the strip, the file rows and, without those, 64 file rows.
ALLOCATE = r'^jal\b.*makeUniqueNoThrow<unsig'
NO_MEMORY = bytes.fromhex('23200500')  # sw zero,0(a0): the call returns an empty owner through a0
FAILED = 'Failed to save screenshot'


def patches(elf, mode):
    """{address: bytes}: the allocations that fail in this run."""
    if mode == 'plain':
        return {}
    table = recovery.functions(elf)
    start = faults.find(table, PREPARE)
    size = next(size for place, size in table.values() if place == start)
    calls = [row for row in faults.listing(elf, start, size) if faults.re.search(ALLOCATE, row[2])]
    if len(calls) != 3 or any(length != 4 for _, length, _ in calls):
        raise RuntimeError(f'{PREPARE}: found {calls}, expected three allocations of 4 bytes')
    return {place: NO_MEMORY for place, _, _ in (calls[1:2] if mode == 'tight' else calls[1:])}


def same_picture(bmp, png, orientation, inverted=False):
    """The emulator shows the panel upright. The file is turned with the screen."""
    from PIL import Image
    with Image.open(bmp) as saved, Image.open(png) as shown:
        shown = shown.convert('1', dither=Image.Dither.NONE)
        # The file is written from logical rows before the panel's polarity change.
        if inverted:
            shown = shown.point(lambda value: 255 - value)
        saved = saved.convert('1').rotate(90 * orientation, expand=True)
        return saved.size == shown.size and saved.tobytes() == shown.tobytes()


def judge(kind, mode, result):
    """The reasons why this run did not save the screen that it shows."""
    bad = list(result['crash'])
    if result['boots'] != 1:
        bad.append(f"{result['boots']} boots")
    if not {'before', 'end'} <= set(result['shots']):
        return bad + ['the run has no last picture']
    expected = dict.fromkeys(('before', 'end'), KINDS[kind][2])
    opened = {name: result['activities'][name] for name in expected}
    if opened != expected:
        bad.append(f'screens {opened}, expected {expected}')
    if result['shots']['before'] != result['shots']['end']:
        bad.append('the screen differs after the screenshot')
    count = 0 if mode == 'refused' else 1
    if len(result['files']) != count:
        bad.append(f"{len(result['files'])} files, expected {count}")
    if not all(result['equal']):
        bad.append('the file differs from the screen')
    if result['failed'] != (mode == 'refused'):
        bad.append(f'"{FAILED}" is {"" if result["failed"] else "not "}in the log')
    # The border and the screen without it.
    if len(result['refreshes']) != 2 * count:
        bad.append(f"refreshes {result['refreshes']}, expected {2 * count}")
    return bad


def run(args, identity, kind, orientation, machine, mode):
    group_id, count, _, _ = KINDS[kind]
    suite = json.loads((capture.HERE / 'screens.json').read_text())
    group, = (group for group in suite['groups'] if group['id'] == group_id)
    group = dict(group, screens=group['screens'][:count],
                 settings=dict(group['settings'], orientation=orientation))
    name = f'{kind}-o{orientation}-{mode}'
    result = faults.run(args, identity, CASE, machine, name, group, patches(args.build / 'firmware.elf', mode))
    out = args.out / f'{CASE}-{machine}-{name}'
    result['equal'] = [same_picture(path, out / 'run/shots/before.png', orientation) for path in out.glob('*.bmp')]
    result['failed'] = any(FAILED in row['line'] for row in capture.records(out / 'run/console.jsonl'))
    capture.save(out / 'result.json', result)
    return result


def cases(machines):
    for kind, (_, _, _, orientations) in KINDS.items():
        for machine in machines:
            for orientation in orientations:
                for mode in MODES + (('refused',) if kind == 'definition' and orientation in (0, 3) else ()):
                    yield kind, orientation, machine, mode


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES)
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
        runs = {case: pool.submit(run, args, identity, *case) for case in cases(args.machines)}
        for (kind, orientation, machine, mode), future in runs.items():
            bad = judge(kind, mode, future.result())
            failed += bool(bad)
            print('FAIL' if bad else 'PASS', kind, f'{machine} o{orientation}', mode, *bad, sep=' | ', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
