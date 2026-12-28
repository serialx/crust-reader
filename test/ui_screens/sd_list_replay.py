"""Check the first firmware screenshot and hold popup with SD menu text.

python3 test/ui_screens/sd_list_replay.py --build .pio/build/ui_oracle \
    --emulator-identity /path/to/emulator-identity.json --out NEW_DIR --slots 1 2

Add --sleep-menu to check the menu under transparent sleep art instead.
"""
import argparse
from pathlib import Path
import subprocess

import capture
import fixtures
import guard_pair
from presentation_faults import CHORD, page_kept
import receipts


def steps_for(suite, machine, group):
    groups = {g['id']: g for g in suite['groups']}
    if group == 'menu':
        clips = groups['clippings']
        steps = capture.steps_for(dict(clips, screens=clips['screens'][:1]), machine)
        return steps + [
            'wait:4', 'press:confirm', 'wait-quiet:2', 'shot:menu', 'heap:menu',
            'wait:2', *CHORD, 'wait:6', 'wait-quiet:2', 'shot:restored',
            'mark:power', 'press:power:1600', 'wait-log:Entering deep sleep',
            'wait-quiet:2', 'shot:sleep', 'mark:asleep', 'heap:sleep']
    bookmark = groups['bookmarks']['screens'][0]
    # Saving the clipping last leaves the reader's kerning for "ow" in
    # "Down" resident. Opening just a saved bookmark does not exercise it.
    save = dict(groups['clippings']['screens'][0], steps=[
        'wait:4', 'press:confirm', 'press:down', 'press:confirm', 'press:confirm', 'press:confirm'])
    move = ['press:up', 'press:up'] if group == 'bookmarks' else ['press:down']
    menu = dict(groups[group]['screens'][1], id='menu', steps=['wait:4', 'press:confirm', *move])
    steps = capture.steps_for(dict(groups[group], screens=[bookmark, save, menu]), machine)
    return steps + [
        'mark:entry', 'press:confirm', 'wait-quiet:2', 'shot:list', 'mark:shown', 'heap:list',
        'wait:2', *CHORD, 'wait:6', 'wait-quiet:2', 'shot:restored',
        'mark:hold', 'press:confirm:1200', 'wait-quiet:2', 'shot:popup', 'mark:back', 'heap:popup',
        'press:back', 'wait-quiet:2', 'shot:again', 'heap:again',
        'press:confirm:1200', 'wait-quiet:2', 'shot:again-popup', 'heap:again-popup']


def verify(case, cli, group, orientation):
    console = capture.records(case / 'run/console.jsonl')
    capture.check_ui_font(console, 'NotoSans')
    events = capture.records(case / 'run/run.jsonl')
    shots = {e['name']: e for e in events if e.get('step') == 'shot'}
    marks = {e['name']: e['panel_refreshes'] for e in events if e.get('step') == 'mark'}
    lines = [r['line'] for r in console]
    if group == 'menu':
        if capture.activity_at(console, shots['menu']['t']) != 'EpubReaderMenu':
            raise ValueError('Did not reach the reader menu')
        menu = case / 'run' / shots['menu']['file']
        saved = capture.check_picture(case, cli, lines, menu, group, orientation)
        bmp, = case.glob('*.bmp')
        if not capture.same_picture(bmp, case / 'run' / shots['restored']['file'], orientation):
            raise ValueError('Menu changed after screenshot feedback')
        if marks['asleep'] - marks['power'] != 2 or not page_kept(menu, case / 'run' / shots['sleep']['file']):
            raise ValueError('Expected two refreshes with the reader menu behind the sleep picture')
        print(case.name, 'BMP', saved, 'sleep', shots['sleep']['pixels_sha256'])
        return
    if capture.activity_at(console, shots['list']['t']) != 'EpubReader' + group.title():
        raise ValueError('Did not reach the requested list')
    # Clippings first paints the loading notice. Neither list should need
    # another panel refresh to correct the positions of the button labels.
    if marks['shown'] - marks['entry'] != (2 if group == 'clippings' else 1):
        raise ValueError('Unexpected refresh count on entry')
    failures = []
    try:
        saved = capture.check_picture(case, cli, lines, case / 'run' / shots['list']['file'], group, orientation)
    except ValueError as exc:
        failures.append(str(exc))
    if marks['back'] - marks['hold'] != 1 or any('Option popup refused' in line for line in lines):
        failures.append('First hold did not draw one popup')
    if failures:
        raise ValueError(', '.join(failures))
    pictures = {name: e['pixels_sha256'] for name, e in shots.items()}
    if pictures['list'] != pictures['restored'] or pictures['list'] != pictures['again']:
        raise ValueError('List changed after screenshot feedback or Back')
    if pictures['popup'] == pictures['list'] or pictures['popup'] != pictures['again-popup']:
        raise ValueError('First popup absent or different from second popup')
    print(case.name, 'BMP', saved, 'popup', pictures['popup'])


def run(args):
    tools = receipts.read(args.emulator_identity)
    suite = receipts.read(Path(__file__).with_name('screens.json'))
    errors = []
    with guard_pair.trace_build(args.build) as build:
        for orientation in ((3,) if args.sleep_menu else (3, 0)):
            for group in (('menu',) if args.sleep_menu else ('bookmarks', 'clippings')):
                case = args.out.resolve() / f'{args.machine}-o{orientation}-{group}'
                case.mkdir(parents=True)
                settings = dict(suite['settings'], orientation=orientation, screenInverted=0, uiTheme=3,
                                readerMenuStyle=0, dictionaryName='Oracle', uiFontFamilyName='NotoSans')
                if args.sleep_menu:
                    settings['sleepScreen'] = 7
                capture.save(case / 'settings.json', settings)
                capture.save(case / 'state.json', {'showBootScreen': True})
                assets = fixtures.prepare(case, 'reader+sd-ui-font' + ('+overlay' if args.sleep_menu else ''))
                assets.extend((case / name, '/.crosspoint') for name in ('settings.json', 'state.json'))
                steps = steps_for(suite, args.machine, group)
                (case / 'steps').write_text('\n'.join(steps) + '\n')
                cmd = [tools['cli'], 'run', build, '--machine', args.machine, '--qemu', Path(tools['qemu']).parent,
                       '--sleep', 'off', '--trace', '--rtc', capture.RTC, '--input-quiet', '200', '--timeout', '120',
                       '--out', case / 'run', '--script', case / 'steps', '--qemu-arg=-plugin',
                       f"--qemu-arg={tools['wire_plugin']},out={case}/wire"]
                for path, target in assets:
                    cmd.extend(['--put', f'{path}={target}'])
                with receipts.slot(args.slots), (case / 'stdout').open('w') as out:
                    subprocess.run(cmd, stdout=out, check=True)
                try:
                    verify(case, tools['cli'], group, orientation)
                except ValueError as exc:
                    errors.append(f'{case.name}: {exc}')
    if errors:
        raise ValueError('\n'.join(errors))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('emulator-identity', 'build', 'out'):
        parser.add_argument('--' + key, type=Path, required=True)
    parser.add_argument('--machine', choices=('x3', 'x4'), default='x3')
    parser.add_argument('--sleep-menu', action='store_true')
    parser.add_argument('--slots', type=int, nargs='+', required=True, choices=range(1, receipts.POOL + 1))
    run(parser.parse_args())
