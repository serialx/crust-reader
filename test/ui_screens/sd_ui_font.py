"""Exercise the UC8279d UI with a public .cpfont family. Emulator only.

--family is a folder FAMILY with the files FAMILY_8, _10, _12 and _14.cpfont. The unpacked
public font of the sd-font fixture (fixtures.py) can serve as all four.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess

from capture import activity_at, records, save, steps_for
from fixtures import prepare

# The interface font is built in and falls back to the reader font on the card. Only then does a
# popup lend its labels before the first paint (ReaderOptionAccess::borrow).
FALLBACK = 'reader-popups-fallback'


def check_group(args, settings, group):
    case = args.out / group['id']
    case.mkdir(parents=True)
    config = dict(settings, **group.get('settings', {}))
    if group['id'] != FALLBACK:
        config['uiFontFamilyName'] = args.family.name
    save(case / 'settings.json', config)
    save(case / 'state.json', {'showBootScreen': True})
    files = [(case / name, '/.crosspoint') for name in ('settings.json', 'state.json')]
    files.extend(prepare(case, group['fixture']))
    files.append((args.family, '/.fonts'))
    script = case / 'steps'
    steps = ['timeout:60']
    for step in steps_for(group, 'x3'):
        if group['id'] in ('library', 'status-cache', 'library-search'):
            # Avoid key repeat during SD font painting and let consecutive inputs settle.
            if step in ('press:up', 'press:down', 'press:left', 'press:right'):
                step += ':75'
            if step.startswith('press:') and steps[-1].startswith('press:'):
                steps.append('wait-quiet:1')
        steps.append(step)
    script.write_text('\n'.join(steps) + '\n')
    run = case / 'run'
    command = [args.cli, 'run', args.build, '--machine', 'x3', '--qemu', args.qemu,
               '--qemu-arg=-global', '--qemu-arg=uc8279.uc8253=off', '--sleep', 'off',
               '--rtc', '2026-01-01T09:00:00', '--timeout', '150', '--script', script,
               '--no-frames', '--out', run]
    for path, target in files:
        command.extend(['--put', f'{path}={target}'])
    with (case / 'launch.log').open('w') as log:
        result = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT)
    (run / 'card.img').unlink(missing_ok=True)
    text = (run / 'log.txt').read_text(errors='replace')
    failure = re.search(r'Cannot record list|Cannot build or paint Home|Screen glyph missing|UI pixel miss|'
                        r'UI font .*failed|using built-in|end failed|List stopped at a refused item|'
                        r'Guru Meditation|panic.ed|assert failed', text)
    if failure or result.returncode:
        raise RuntimeError(failure.group() if failure else f'emulator exit {result.returncode}')
    if f'Found family: {args.family.name} (' not in text:
        raise RuntimeError('SD font not discovered')
    if group['id'] == FALLBACK and (f'Loaded SD card font family: {args.family.name}' not in text or
                                    'SD glyphs for UI fallback' in text):
        raise RuntimeError('The family needs files of 8, 10, 12 and 14 pt and a script beyond Latin')
    console = records(run / 'console.jsonl')
    shots = {row['name']: row for row in records(run / 'run.jsonl') if row.get('step') == 'shot'}
    for screen in group['screens']:
        if 'x3' not in screen.get('machines', ['x3']):
            continue
        shot = shots[screen['id']]
        actual = activity_at(console, shot['t'])
        if actual != screen['activity']:
            raise RuntimeError(f"{screen['id']} reached {actual}, expected {screen['activity']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('cli', 'qemu', 'build', 'family', 'out'):
        parser.add_argument('--' + arg, required=True, type=Path)
    parser.add_argument('groups', nargs='*')
    args = parser.parse_args()
    suite = json.loads(Path(__file__).with_name('screens.json').read_text())
    groups = {g['id']: g for g in suite['groups']}
    # The UI font picker follows Theme, so the last screen of the group starts one row lower.
    display = groups['display']['screens']
    display.insert(-1, dict(id='ui-font-picker', activity='Settings',
                            steps=['press:back', 'press:down', 'press:confirm']))
    display[-1]['steps'].remove('press:down')
    popups = groups['reader-popups']
    groups[FALLBACK] = dict(popups, id=FALLBACK,
                            settings=dict(popups['settings'], sdFontFamilyName=args.family.name, fontSize=14))
    # Use the preferred language to select each non-Latin keyboard, which also enables EN.
    layouts = []
    for index, language in enumerate('EN FR DE ES RU UK BE KK HE AR'.split()):
        name = 'keyboard-' + language
        layouts.append(name)
        groups[name] = dict(groups['keyboard-layers'], id=name,
                            settings=dict(language=language, keyboardLayouts=1 << index))
    selected = args.groups or [name for name in groups if name.startswith(('home-theme-', 'sleep-'))] + [
        'files', 'library', 'library-search', 'general', 'display', 'reader-settings',
        'controls', 'library-settings', 'status-cache', 'keyboard-layers', 'reader',
        'reader-popups', FALLBACK, 'toolbar', 'reader-text', 'reader-status-hidden'] + layouts
    failed = []
    for name in selected:
        try:
            check_group(args, suite['settings'], groups[name])
        except (RuntimeError, KeyError) as error:
            print(name, error, flush=True)
            failed.append(name)
        else:
            print(name, 'passed', flush=True)
    if failed:
        raise SystemExit(f'Failed groups: {failed}')


if __name__ == '__main__':
    main()
