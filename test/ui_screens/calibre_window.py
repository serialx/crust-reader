#!/usr/bin/env python3
"""Compare a paced Calibre upload on X4 UC8279 with the published 2.1.0 image."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time

import capture
import exercise
import guard_pair


PUBLISHED = '84a98c7ec30b6577f15c9fa8dd83304b46952bff47e941ff794d428dc3021cb0'
PARTS = range(0, 91, 15)
STOPS = ['server', *(f'bar{x}' for x in PARTS), 'done', 'cleared']


def upload(control, port):
    def pause(name):
        control('wait:5.3', 'mark:' + name, 'shot:' + name)

    guard_pair.held_upload(port, pause, percentages=PARTS)
    control('wait:7', 'mark:cleared', 'shot:cleared')


def record(image, identity, root, slot):
    root.mkdir(parents=True)
    run = root / 'run'
    port = 29500 + slot
    # The same empty card and saved emulator network as the font fixture.
    assets, _ = exercise.prepare(exercise.FONT, root, port)
    cli = identity['cli']
    cmd = [cli, 'run', image, '--elf', 'none', '--machine', 'x4', '--panel', 'uc8279-68',
           '--qemu', Path(identity['qemu']).parent, '--sleep', 'off', '--input-quiet', '200',
           '--wifi', '--hold', '--hold-timeout', '90', '--out', run, '--qemu-arg=-plugin',
           f"--qemu-arg={identity['wire_plugin']},out={root}/wire"]
    for path, dest in assets:
        cmd.extend(['--put', f'{path}={dest}'])
    cmd.extend(['wait:10', 'wait-quiet:2', 'press:down', 'press:down', 'press:confirm', 'press:down',
                'press:confirm', 'wait:10', 'wait-quiet:2', 'mark:server', 'shot:server'])
    env = dict(os.environ, X4NET=f'-nic user,model=esp32_wifi,restrict=on,hostfwd=tcp:127.0.0.1:{port}-:81')
    with (root / 'stdout').open('w') as out, (root / 'stderr').open('w') as err:
        def control(*steps):
            subprocess.run([cli, 'do', '--session', run, *steps], stdout=out, stderr=err, timeout=45, check=True)

        with subprocess.Popen(cmd, stdout=out, stderr=err, env=env) as runner:
            try:
                deadline = time.monotonic() + 90
                while not (run / 'session.json').exists():
                    if runner.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError(f'{root}: server did not start')
                    time.sleep(0.05)
                upload(control, port)
            finally:
                if runner.poll() is None:
                    # The stop client waits for the runner to be reaped.
                    with subprocess.Popen([cli, 'stop', '--session', run], stdout=out, stderr=err) as stop:
                        try:
                            if runner.wait(timeout=30) or stop.wait(timeout=30):
                                raise RuntimeError(f'{root}: capture failed')
                        finally:
                            if runner.poll() is None:
                                runner.kill()
                            if stop.poll() is None:
                                stop.kill()
    dest = root / 'uploaded'
    name, length = guard_pair.UPLOAD
    subprocess.run([cli, 'sd', 'get', run / 'card.img', '/' + name, dest], check=True)
    if dest.read_bytes() != b'x' * length:
        raise ValueError(f'{root}: wrong upload')


def observations(root):
    events = capture.records(root / 'run/run.jsonl')
    marks = [e for e in events if e.get('step') == 'mark']
    shots = [e for e in events if e.get('step') == 'shot']
    if any([e['name'] for e in group] != STOPS for group in (marks, shots)) or any(
            e.get('ok') is False for e in events):
        raise ValueError(f'{root}: missing or failed Calibre step')
    pixels = [e['pixels_sha256'] for e in shots]
    if pixels[0] != pixels[-1] or len(set(pixels)) != len(STOPS) - 1:
        raise ValueError(f'{root}: expected seven progress pictures, completion and clear')
    frames, _, count = guard_pair.wire(root / 'wire')
    if [m['panel_refreshes'] for m in marks] != list(range(count + 1 - len(STOPS), count + 1)):
        raise ValueError(f'{root}: expected one refresh per status change')
    # Include every CS boundary from the initial NEW write through the last OLD reseed.
    triggers = [i for i, row in enumerate(frames) if row.startswith('12 ')]
    starts = [i - 26 for i in triggers[-len(STOPS):]]
    if len(triggers) != count or starts != list(range(len(frames) - len(STOPS) * 30, len(frames), 30)):
        raise ValueError(f'{root}: unexpected FAST transaction boundaries')
    rows = []
    for name, start, pixel in zip(STOPS, starts, pixels, strict=True):
        tx = frames[start:start + 30]
        commands = ('13 - 50 - e0 - e5 - 03 - e1 - 91 90 ' + '- ' * 9 + '00 - - 12 92 10 -').split()
        if [r.split()[0] for r in tx] != commands or not tx[1].startswith('- 60000 ') or tx[-1] != tx[1]:
            raise ValueError(f'{root}: invalid FAST planes at {name}')
        rows.append((pixel, tx))
    return rows


def compare(expected, actual):
    for name, (before, a), (after, b) in zip(STOPS, expected, actual, strict=True):
        if before != after:
            raise ValueError(f'{name}: picture differs')
        if a != b:
            changed = [i for i, pair in enumerate(zip(a, b, strict=True)) if pair[0] != pair[1]]
            field = 'PTL window after 0x90' if all(14 <= i <= 22 for i in changed) else 'panel transfer'
            raise ValueError(f'{name}: {field} differs at records {changed}')


def check(reference, candidate):
    expected = observations(reference)
    # Replace just the first PTL byte in one transaction with the full-window value.
    bad = [(pixel, tx.copy()) for pixel, tx in expected]
    bad[1][1][14] = expected[0][1][14]
    try:
        compare(expected, bad)
    except ValueError as error:
        if 'PTL window' not in str(error):
            raise
    else:
        raise ValueError('changed window byte was accepted')
    compare(expected, observations(candidate))
    print('Matched the server and nine FAST status updates, including every PTL byte. Negative check passed.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('published', 'candidate', 'identity', 'out'):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    sys.path.insert(0, str(capture.HERE.parents[1] / "scripts"))
    import receipts
    identity = json.loads(args.identity.read_bytes())
    if capture.sha(args.published) != PUBLISHED:
        parser.error('expected the published CrossPoint 2.1.0 X3/X4 image')
    for key in ('cli', 'qemu', 'wire_plugin'):
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            parser.error(f'{key} identity mismatch')
    out = args.out.resolve()
    for side in ('published', 'candidate'):
        with receipts.slot(range(1, receipts.POOL + 1)) as slot:
            record(getattr(args, side).resolve(), identity, out / side, slot)
    check(out / 'published', out / 'candidate')


if __name__ == '__main__':
    main()
