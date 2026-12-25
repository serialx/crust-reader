#!/usr/bin/env python3
"""Run settings screens on one ui_oracle image, then compare two such runs.

For each case it keeps the pictures, the panel bytes, settings.json from the card, the log lines of the
settings store and heap marks after each picture. A case is BOARD-START or BOARD-GROUP. The starts put an old,
damaged, missing or out-of-range settings.json on the card, walk through the settings and change one row. A group
is one of screens.json in portrait with the ordinary theme.

  settings_pair.py run --build BUILD --emulator-identity JSON --out OUT [--gdb GDB] [--slots 1 2] CASE...
  settings_pair.py compare PARENT_OUT CANDIDATE_OUT
"""
import argparse
import concurrent.futures
import fcntl
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

import capture
import fault
import fixtures
import network_heap

sys.path.insert(0, str(capture.HERE.parent / 'panel_reference'))
from reference import wire

# Old names and forms that loading converts. Everything else is missing and gets its default.
OLD = {'fontFamily': 2, 'fontSize': 1, 'lineSpacing': 3, 'sleepTimeout': 4, 'touchReaderControls': 2,
       'doubleClickPwrLight': 1, 'frontButtonBack': 1, 'frontButtonConfirm': 1, 'statusBarTitle': 1,
       'sleepScreen': 3, 'uiTheme': 2}
STARTS = {
    'old': json.dumps(OLD),
    'damaged': json.dumps(OLD, indent=2)[:90],
    'missing': None,
    'out-of-range': json.dumps(dict(OLD, uiTheme=200, sleepScreen=77, sleepTimeoutMinutes=250, screenInverted=9,
                                    paragraphIndentSpaces=99, orientation=-1, refreshFrequency='text',
                                    dictionaryName='d' * 300, opdsDownloadFolder=7, language='zz')),
}
WALK = dict(id='start', settings={}, screens=[
    dict(id='home', activity='Home', steps=[]),
    dict(id='list', activity='SettingsList', steps=['press:up', 'press:confirm']),
    dict(id='general', activity='Settings', steps=['press:confirm']),
    dict(id='display', activity='Settings', steps=['press:back', 'press:down', 'press:confirm']),
    dict(id='toggled', activity='Settings', steps=['press:down', 'press:confirm']),
    dict(id='chosen', activity='Settings', steps=['press:down', 'press:confirm']),
    dict(id='reader', activity='Settings', steps=['press:back', 'press:back', 'press:down', 'press:confirm']),
    dict(id='controls', activity='Settings', steps=['press:back', 'press:down', 'press:confirm'])])


def lock(numbers):
    """Hold one free slot of the machine's pool."""
    import time
    while True:
        for number in numbers:
            handle = open(f'/tmp/crust/emulator.slot{number}', 'a+')
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return handle
            except BlockingIOError:
                handle.close()
        time.sleep(1)


def run_case(args, identity, suite, case):
    board, name = case.split('-', 1)
    root = args.out / case
    root.mkdir(parents=True)
    group = next((g for g in suite['groups'] if g['id'] == name), WALK)
    if group is WALK and name not in STARTS:
        raise ValueError(f'Unknown case {case}')
    assets = fixtures.prepare(root, group.get('fixture', 'empty'))
    configs = {'settings.json': dict(suite['settings'], orientation=0, screenInverted=0, **group.get('settings', {})),
               'state.json': {'showBootScreen': True}, **group.get('config_files', {})}
    for file, data in configs.items():
        capture.save(root / file, data)
        assets.append((root / file, '/.crosspoint'))
    if group is WALK:
        if STARTS[name] is None:
            assets.pop(-2)
        else:
            (root / 'settings.json').write_text(STARTS[name])
    steps = []
    for step in capture.steps_for(group, board):
        steps.append(step)
        if step.startswith('mark:after-'):
            steps.append('heap:' + step[11:])
    (root / 'steps').write_text('\n'.join(steps) + '\n')
    cmd = [identity['cli'], 'run', args.build, '--machine', board, '--qemu', Path(identity['qemu']).parent,
           '--sleep', 'off', '--rtc', capture.RTC, '--input-quiet', str(group.get('input_quiet_ms', 200)),
           '--timeout', '90', '--out', root / 'run', '--script', root / 'steps',
           '--qemu-arg=-plugin', f"--qemu-arg={identity['wire_plugin']},out={root}/wire"]
    for path, target in assets:
        cmd += ['--put', f'{path}={target}']
    slot = lock(args.slots)
    try:
        with (root / 'stdout').open('w') as out, (root / 'stderr').open('w') as err:
            if group.get('fault'):
                code = fault.run_with_breakpoint([str(x) for x in cmd], args.build, root, out, err, args.gdb, group['fault'])
            else:
                code = subprocess.run(cmd, stdout=out, stderr=err).returncode
    finally:
        slot.close()
    if code:
        raise RuntimeError(f'{case}: emulator exit {code}')
    events = capture.records(root / 'run/run.jsonl')
    logs = capture.records(root / 'run/console.jsonl')
    heaps = [e for e in events if e.get('step') == 'heap']
    if any(e.get('ok') is False for e in events) or any(h['corrupt'] for e in heaps for h in e['heaps']):
        raise ValueError(f'{case}: failed step or corrupt heap')
    shots = {e['name']: [e['pixels_sha256'], capture.activity_at(logs, e['t'])] for e in events if e.get('step') == 'shot'}
    for screen in group['screens']:
        if board in screen.get('machines', [board]) and shots[screen['id']][1] != screen['activity']:
            raise ValueError(f"{case}/{screen['id']} reached {shots[screen['id']][1]}")
    frames, _, triggers = wire(root / 'wire', 0x12 if board == 'x3' else 0x20)
    saved = root / 'saved.json'
    subprocess.run([identity['cli'], 'sd', 'get', root / 'run/card.img', '/.crosspoint/settings.json', saved], check=True)
    capture.save(root / 'result.json', {
        'shots': shots, 'triggers': triggers, 'wire': hashlib.sha256('\n'.join(frames).encode()).hexdigest(),
        'settings.json': saved.read_text(),
        'log': [re.sub(r'^\[?\d+\]?\s*', '', r['line']) for r in logs if re.search(r'\[(CPS|SET|STORE|JSON)\w*\]', r['line'])],
        'heap': [[e['name'], e['free'], e['min_free'], e['largest']] for e in heaps]})
    (root / 'run/card.img').unlink()
    (root / 'wire').unlink(missing_ok=True)
    print(case, 'captured', flush=True)


def run(args):
    identity = json.loads(args.emulator_identity.read_text())
    suite = json.loads((capture.HERE / 'screens.json').read_text())
    args.build, args.out = args.build.resolve(), args.out.resolve()
    failed = []

    def job(case):
        try:
            run_case(args, identity, suite, case)
        except Exception as error:
            failed.append(case)
            print(case, 'FAILED', repr(error)[:300], flush=True)

    with concurrent.futures.ThreadPoolExecutor(len(args.slots)) as pool:
        list(pool.map(job, args.cases))
    return bool(failed)


def compare(args):
    sides = [{p.parent.name: json.loads(p.read_text()) for p in side.glob('*/result.json')}
             for side in (args.parent, args.candidate)]
    if not sides[0] or sides[0].keys() != sides[1].keys():
        print('Cases on one side only', sorted(sides[0].keys() ^ sides[1].keys()))
        return 1
    failed = 0
    for case, old in sorted(sides[0].items()):
        new = sides[1][case]
        fields = [k for k in old if k != 'heap' and old[k] != new[k]]
        heap = [f'{a[0]} {b[1] - a[1]:+} {b[2] - a[2]:+} {b[3] - a[3]:+}' for a, b in zip(old['heap'], new['heap']) if a != b]
        network = network_heap.is_network(case)
        less = [a[0] for a, b in zip(old['heap'], new['heap']) if b[1] < a[1] - 64 or b[2] < a[2]]
        failed += bool(fields or less and not network)
        print(case, 'DIFFERS ' + ' '.join(fields) if fields else 'equal', *(['LESS HEAP at', *less] if less else []),
              *(['(network, recorded)'] if network else []))
        if heap:
            print('    heap free/minimum/largest:', ', '.join(heap))
    print(f'{len(sides[0])} cases compared, {failed} differ')
    return bool(failed)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(required=True)
    p = sub.add_parser('run')
    p.set_defaults(call=run)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--gdb', type=Path)
    p.add_argument('--slots', type=int, nargs='+', default=[1], help='emulator slots of the machine that this run may use')
    p.add_argument('cases', nargs='+')
    p = sub.add_parser('compare')
    p.set_defaults(call=compare)
    p.add_argument('parent', type=Path)
    p.add_argument('candidate', type=Path)
    args = parser.parse_args()
    return args.call(args)


if __name__ == '__main__':
    sys.exit(main())
