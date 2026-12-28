"""Check a 12-hour SD UI clock through screenshot feedback and transparent sleep on X3."""
import argparse
import json
from pathlib import Path

import capture
import contracts
import fault
import fixtures
from presentation_faults import CHORD
import receipts
from sd_ui_sleep import check_picture


def run(args):
    suite = json.loads(Path(__file__).with_name('screens.json').read_text())
    group = next(g for g in suite['groups'] if g['id'] == 'draw-sd-' + args.screen)
    contract = contracts.expected_contract(suite, group, 'x3', 0, 0)
    root = args.out.resolve()
    root.mkdir(parents=True)
    tools = json.loads(args.emulator_identity.read_text())
    configs = contract['configs']
    configs['settings.json']['sleepScreen'] = 7
    for name, data in configs.items():
        capture.save(root / name, data)
    assets = [(root / name, '/.crosspoint') for name in configs]
    assets.extend(fixtures.prepare(root, contract['fixture'] + '+overlay'))
    steps = ['ready', *group['screens'][0]['steps'], 'wait-quiet:2', 'shot:before',
             'heap:before', 'wait:3', *CHORD, 'wait:6', 'wait-quiet:2', 'shot:start',
             'press:power:1600', 'wait-log:Entering deep sleep', 'wait-quiet:1', 'shot:sleep']
    (root / 'steps').write_text('\n'.join(steps) + '\n')
    cmd = [tools['cli'], 'run', str(args.build.resolve()), '--machine', 'x3', '--qemu',
           str(Path(tools['qemu']).parent), '--sleep', 'off', '--rtc', f'2026-01-01T{args.hour}:00:00',
           '--input-quiet', '200', '--timeout', '150', '--script', str(root / 'steps'),
           '--out', str(root / 'run'), '--no-frames']
    for path, destination in assets:
        cmd.extend(['--put', f'{path}={destination}'])
    with receipts.slot(args.slots), (root / 'stdout').open('w') as out, (root / 'stderr').open('w') as err:
        if fault.run_with_breakpoint(cmd, args.build.resolve(), root, out, err, args.gdb,
                                     'displayed-source', after=(out.name, 'heap:before', 1)):
            raise RuntimeError(f'Capture failed in {root}')
    verify(root, args.screen, tools['cli'])


def verify(root, screen, cli):
    folder = root / 'run/shots'
    logs = capture.records(root / 'run/console.jsonl')
    capture.check_ui_font(logs, 'NotoSans')
    if (root / 'gdb.log').read_text().splitlines().count('displayed-source=1') != 1:
        raise ValueError('Missing displayed source at screenshot')
    print(capture.check_picture(root, cli, [r['line'] for r in logs], folder / 'before.png', screen))
    # The reader restores the anti-aliased page in monochrome after feedback.
    # Compare both states to the firmware BMP with the same one-bit conversion.
    bmp, = root.glob('*.bmp')
    if not capture.same_picture(bmp, folder / 'start.png', 0):
        raise ValueError('Screenshot feedback changed the monochrome picture')
    if not check_picture(folder, 7, screen == 'status', 'uc8253'):
        raise ValueError('Transparent overlay changed the underlay outside its bounds')
    print('Transparent overlay preserved the status bar')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('emulator-identity', 'build', 'out', 'gdb'):
        parser.add_argument('--' + key, type=Path, required=True)
    parser.add_argument('--slots', type=int, nargs='+', required=True)
    parser.add_argument('--screen', choices=['status', 'preview'], required=True)
    parser.add_argument('--hour', choices=['09', '21'], required=True)
    run(parser.parse_args())
