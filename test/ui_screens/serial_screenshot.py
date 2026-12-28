#!/usr/bin/env python3
"""Compare CMD:SCREENSHOT with the panel at one portrait matrix screen (emulator only)."""
import argparse
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

from PIL import Image

import capture
import fixtures
import receipts

sys.path.insert(0, str(capture.HERE.parents[1] / 'scripts'))
from screenshot_chunks import ScreenshotChunks


def compare(lines, panel, dark=False):
    chunks = ScreenshotChunks()
    for line in lines:
        result = chunks.feed(line.strip().encode())
        if result:
            width, height, data = result
            # Serial rows are in controller order, before panel inversion.
            frame = Image.frombytes('1', (width, height), bytes(data)).rotate(-90, expand=True)
            shown = panel.convert('1', dither=Image.Dither.NONE)
            if dark:
                shown = shown.point(lambda value: 255 - value)
            if frame.size != shown.size or frame.tobytes() != shown.tobytes():
                raise ValueError('Serial screenshot differs from the panel')
            return len(data)
    raise ValueError('No complete serial screenshot')


def run(args, root):
    suite = json.loads((capture.HERE / 'screens.json').read_bytes())
    group, = [g for g in suite['groups'] if g['id'] == args.group]
    machine = args.machine
    screen = args.screen or group['screens'][0]['id']
    steps = capture.steps_for(group, machine)
    mark = 'after-' + screen
    steps = steps[:steps.index('mark:' + mark) + 1]
    steps += ['wait-log:SCREENSHOT_END|SCREENSHOT_ERROR|event=ERROR', 'wait:1']
    (root / 'steps').write_text('\n'.join(steps) + '\n')
    settings = dict(suite['settings'], orientation=0, screenInverted=int(args.dark))
    settings.update(group.get('settings', {}))
    put = fixtures.prepare(root, group.get('fixture', 'empty'))
    for name, value in dict({'settings.json': settings, 'state.json': {'showBootScreen': True}},
                            **group.get('config_files', {})).items():
        capture.save(root / name, value)
        put.append((root / name, '/.crosspoint'))

    tools = json.loads(args.emulator_identity.read_bytes())
    qemu = Path(tools['qemu'])
    fifo = root / 'input'
    os.mkfifo(fifo)
    wrapper = root / qemu.name
    command = shlex.join([str(qemu), '-L', str(qemu.parents[1] / 'share/qemu')])
    wrapper.write_text(f'#!/bin/sh\nexec {command} "$@" < {shlex.quote(str(fifo))}\n')
    wrapper.chmod(0o700)
    shutil.copyfile(args.build / 'firmware.bin', root / 'firmware.bin')
    cmd = [tools['cli'], 'run', root / 'firmware.bin', '--machine', machine, '--qemu', root,
           '--sleep', 'off', '--rtc', capture.RTC, '--script', root / 'steps', '--out', root / 'run',
           '--timeout', '90', '--input-quiet', str(group.get('input_quiet_ms', 200))]
    for path, target in put:
        cmd += ['--put', f'{path}={target}']
    with receipts.slot(range(1, 9)), fifo.open('r+b', buffering=0) as writer:
        with subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True) as process:
            for line in process.stdout:
                event = json.loads(line)
                if event.get('step') == 'mark' and event.get('name') == mark:
                    writer.write(b'CMD:SCREENSHOT\n')
            if process.wait():
                raise RuntimeError('Emulator did not reach the screenshot or finish the command')
    records = capture.records(root / 'run/console.jsonl')
    with Image.open(root / 'run/shots' / (screen + '.png')) as panel:
        size = compare((row['line'] for row in records), panel, settings['screenInverted'])
    print(f'{machine} {screen} matched all {size} serial bytes')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', required=True, type=Path)
    parser.add_argument('--emulator-identity', required=True, type=Path)
    parser.add_argument('--group', required=True)
    parser.add_argument('--screen', help='default: first screen')
    parser.add_argument('--machine', choices=['x3', 'x4'], default='x3')
    parser.add_argument('--dark', action='store_true')
    args = parser.parse_args()
    with TemporaryDirectory() as folder:
        run(args, Path(folder))


if __name__ == '__main__':
    main()
