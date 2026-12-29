"""Capture cold list entries. Compare images, ordered transfers and heap with --parent.

Use a fresh --out for each side. Examples of case names are x3-xtc-sleep,
x3-section-o3 (first screenshot with landscape configured) and x4-root-quick.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
from pathlib import Path
import subprocess

import capture
import core_set
import fixtures
import guard_pair
import network_heap
from presentation_faults import CHORD, page_kept
import receipts

# Reuse navigation from the screen suite. A case ends before any other screen
# can replace the source under test. Only Display has a value popup on entry.
STOPS = {
    'root': ('general', 2), 'section': ('display', 1), 'clock': ('clock', 1),
    'buttons': ('controls', 2), 'about': ('general', 7), 'ble': ('bluetooth', 1),
    'ko': ('koreader', 2), 'modes': ('transfer', 1), 'wifi': ('wifi', 1),
    'updates': ('fixture-upd-font-3-theme0', 1), 'xtc': ('xtc-chapters-sd-ui-font', 1),
    'transfer': ('hotspot', 1),
}


def prepare(case, root):
    board, name, action = case.split('-')
    suite = receipts.read(capture.HERE / 'screens.json')
    group, length = STOPS[name]
    route = next(row for row in suite['groups'] if row['id'] == group)
    screens = route['screens'][:length]
    expected = screens[-1]['activity']
    settings = dict(suite['settings'], uiTheme=0, screenInverted=0, orientation=0)
    kind = route['fixture']
    cold = action in ('o0', 'o3')
    if cold or 'sd-ui-font' in kind:
        settings.update(uiFontFamilyName='NotoSans', orientation=int(action[1]) if cold else 0)
        if 'sd-ui-font' not in kind:
            kind += '+sd-ui-font'
    if action == 'sleep':
        kind += '+overlay'
        settings.update(sleepScreen=7)
    elif action == 'quick':
        settings.update(sleepScreen=6)
    elif not cold:
        raise ValueError(case)
    assets = fixtures.prepare(root, kind)
    for file, data in [('settings.json', settings), ('state.json', dict(showBootScreen=True))]:
        capture.save(root / file, data)
        assets.append((root / file, '/.crosspoint'))
    steps = ['ready']
    for stop in screens:
        presses = stop['steps']
        steps.extend(presses[board] if isinstance(presses, dict) else presses)
    steps.extend(['wait-quiet:2', 'shot:entry', 'heap:entry'])
    if cold:
        steps.extend(['wait:2', *CHORD, 'wait:6', 'wait-quiet:2', 'shot:restored', 'heap:restored'])
        if name == 'section':
            steps.extend(['press:confirm', 'wait-quiet:2', 'shot:popup', 'heap:popup'])
    else:
        steps.extend(['press:power:1600', 'wait-log:Entering deep sleep', 'wait-quiet:2',
                      'shot:sleep', 'heap:sleep'])
    (root / 'steps').write_text('\n'.join(steps) + '\n')
    # Orientation is a reader preference. Lists marked non-rotating by the
    # suite still have a portrait panel and file with landscape configured.
    return board, expected, assets, settings, settings['orientation'] if route.get('rotates') else 0


def check(case, root, tools, expected, settings, rotation):
    events = capture.records(root / 'run/run.jsonl')
    console = capture.records(root / 'run/console.jsonl')
    shots = {e['name']: e for e in events if e.get('step') == 'shot'}
    if capture.activity_at(console, shots['entry']['t']) != expected:
        raise ValueError(f'{case}: did not reach {expected}')
    if 'uiFontFamilyName' in settings:
        capture.check_ui_font(console, 'NotoSans')
    paths = {name: root / 'run' / shot['file'] for name, shot in shots.items()}
    result = {'shots': {name: capture.sha(file) for name, file in paths.items()}}
    if 'restored' in paths:
        lines = [r['line'] for r in console]
        result['bmp'] = capture.check_picture(root, tools['cli'], lines, paths['entry'],
                                              case, rotation)
        if result['shots']['entry'] != result['shots']['restored']:
            raise ValueError(f'{case}: screenshot feedback changed the list')
        if 'popup' in paths and (result['shots']['entry'] == result['shots']['popup']
                                 or any('Option popup refused' in line for line in lines)):
            raise ValueError(f'{case}: no popup')
    elif settings['sleepScreen'] == 7 and not page_kept(paths['entry'], paths['sleep']):
        raise ValueError(f'{case}: lost the picture behind sleep art')
    frames, _, count = guard_pair.wire(root / 'wire', 0x12 if case.startswith('x3-') else 0x20)
    result.update(wire=hashlib.sha256('\n'.join(frames).encode()).hexdigest(), refreshes=count)
    return result


def take(args, tools, build, case):
    root = args.out.resolve() / case
    root.mkdir(parents=True)
    board, expected, assets, settings, rotation = prepare(case, root)
    cmd = [tools['cli'], 'run', build, '--machine', board, '--qemu', Path(tools['qemu']).parent,
           '--sleep', 'off', '--trace', '--rtc', capture.RTC, '--input-quiet', '200', '--timeout', '100',
           '--out', root / 'run', '--script', root / 'steps', '--qemu-arg=-plugin',
           f"--qemu-arg={tools['wire_plugin']},out={root}/wire"]
    for path, target in assets:
        cmd.extend(['--put', f'{path}={target}'])
    with receipts.slot(args.slots), (root / 'stdout').open('w') as out, (root / 'stderr').open('w') as err:
        subprocess.run(cmd, stdout=out, stderr=err, check=True)
    result = check(case, root, tools, expected, settings, rotation)
    heap = network_heap.read(root, build / 'firmware.elf')
    if not heap.peaks or list(result['shots']) != [mark[0] for mark in heap.marks]:
        raise ValueError(f'{case}: incomplete trace')
    capture.save(root / 'result.json', result)
    capture.save(root / 'heap.json', heap._asdict())
    (root / 'run/card.img').unlink()
    if args.parent:
        parent = args.parent / case
        if result != receipts.read(parent / 'result.json'):
            raise ValueError(f'{case}: presentation differs')
        previous = network_heap.read(parent, args.parent_build / 'firmware.elf')
        verdict = network_heap.judge([previous], [heap], network_heap.is_network(case), 0, False, True)
        capture.save(root / 'heap-verdict.json', verdict)
        if verdict['action'] not in ('accept', 'record'):
            raise ValueError(f'{case}: heap {verdict["action"]}')
    print(case, result['refreshes'], flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('build', 'emulator-identity', 'out', 'gdb'):
        parser.add_argument('--' + key, type=Path, required=True)
    parser.add_argument('--parent', type=Path)
    parser.add_argument('--parent-build', type=Path)
    parser.add_argument('--plugin', type=Path)
    parser.add_argument('--slots', type=int, nargs='+', required=True, choices=range(1, receipts.POOL + 1))
    parser.add_argument('--cases', nargs='+', required=True)
    args = parser.parse_args()
    if bool(args.parent) != bool(args.parent_build):
        parser.error('supply both --parent and --parent-build')
    tools = receipts.environment(args)['emulator']
    if args.plugin:
        core_set.hook(args.plugin.resolve())
    with guard_pair.trace_build(args.build.resolve()) as build, ThreadPoolExecutor(min(3, len(args.slots))) as pool:
        jobs = [pool.submit(take, args, tools, build, name) for name in args.cases]
        for job in jobs:
            job.result()


if __name__ == '__main__':
    main()
