#!/usr/bin/env python3
"""Check that serial control reports a settled reader as ready, on a `device_control` image in eink-qemu.

capture.py cannot see this: the pictures are right while STATE stays busy and PRESS is refused.
The emulator has no step for serial input. A wrapper gives QEMU a pipe as its console input.
"""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import threading

import capture
import fixtures

LAST_CHAPTER = ['press:confirm', 'press:confirm', 'wait-log:Page render', 'wait-quiet:2', 'press:confirm',
                'wait-quiet:1', 'press:confirm', 'wait-quiet:1', 'press:down', 'wait-quiet:1', 'press:confirm',
                'wait-quiet:2']
# A case is its fixture and its steps. `state:NAME` asks for STATE, `control:BUTTON` presses over serial.
CASES = {
    # Without a next book there is no menu: Back goes Home and the previous-page key returns.
    'end-book-previous': ('reader', LAST_CHAPTER + [
        'state:last-chapter', 'press:right', 'wait-quiet:2', 'state:end', 'press:left', 'wait-quiet:2', 'wait:5',
        'state:returned', 'control:PAGE_FORWARD', 'wait-quiet:2', 'state:end-again']),
    # The menu of the next book is open here, and Back takes its "last page" action.
    'end-book-next-back': ('reader-next', LAST_CHAPTER + [
        'state:last-chapter', 'press:right', 'wait-quiet:2', 'state:end', 'press:back', 'wait-quiet:2', 'wait:5',
        'state:returned', 'control:PAGE_FORWARD', 'wait-quiet:2', 'state:end-again']),
    'xtc-end-previous': ('xtc', [
        'press:confirm', 'press:confirm', 'wait-log:Rendered page', 'wait-quiet:2', 'press:confirm', 'wait-quiet:1',
        'press:down', 'press:confirm', 'wait-quiet:2', 'state:last-chapter', 'press:right', 'wait-quiet:2',
        'state:end', 'press:left', 'wait-quiet:2', 'wait:5', 'state:returned', 'control:PAGE_FORWARD',
        'wait-quiet:2', 'state:end-again']),
}


def expand(steps):
    """The emulator steps, and the serial line to send at each mark."""
    script, lines = capture.start_steps({}, False), {}
    for step in steps:
        kind, _, name = step.partition(':')
        if kind not in ('state', 'control'):
            script.append(step)
            continue
        number = len(lines) + 1
        mark = f'serial-{number}'
        command = 'STATE' if kind == 'state' else 'PRESS'
        lines[mark] = f'CMD:{command} {number}' + (f' {name}' if kind == 'control' else '')
        # STATE has one answer. A press ends with INPUT_DONE, or with ERROR when it is refused.
        script += ['mark:' + mark, f'wait-log:id={number} .*event=(STATE|INPUT_DONE|ERROR)']
        if kind == 'state':
            script += ['shot:' + name, 'heap:' + name]
    return script, lines


def fields(line):
    return dict(part.split('=', 1) for part in line.split() if '=' in part)


def verdict(steps, console):
    """The problems of one run: a missing or busy STATE, a refused press, a wrong place."""
    answers = {}
    for row in console:
        match = re.search(r'\[CTL\] (id=(\d+) .*event=(STATE|INPUT_DONE|ERROR).*)', row['line'])
        if match:
            answers.setdefault(int(match[2]), fields(match[1]))
    problems, places, number = [], {}, 0
    for step in steps:
        kind, _, name = step.partition(':')
        if kind not in ('state', 'control'):
            continue
        number += 1
        answer = answers.get(number, {'event': 'none'})
        if kind == 'control':
            if answer['event'] != 'INPUT_DONE':
                problems.append(f'press {name}: {answer["event"]} {answer.get("reason", "")}'.rstrip())
        elif answer.get('available') != '1' or answer.get('busy') != '0':
            problems.append(f'{name}: available={answer.get("available")} busy={answer.get("busy")}')
        places[name] = (answer.get('spine'), answer.get('page'))
    if places['returned'] != places['last-chapter']:
        problems.append(f'the return shows {places["returned"]}, not {places["last-chapter"]}')
    if places['end'] == places['last-chapter'] or places['end-again'] != places['end']:
        problems.append(f'"End of book" is {places["end"]}, then {places["end-again"]}')
    return problems


def run(name, board, build, identity, out):
    fixture, steps = CASES[name]
    case = out / f'{board}-{name}'
    (case / 'config').mkdir(parents=True)
    suite = json.loads((capture.HERE / 'screens.json').read_text())
    capture.save(case / 'config/settings.json', dict(suite['settings'], orientation=0, screenInverted=0))
    capture.save(case / 'config/state.json', {'showBootScreen': True})
    assets = fixtures.prepare(case, fixture)
    script, lines = expand(steps)
    (case / 'steps.txt').write_text('\n'.join(script) + '\n')
    qemu = Path(identity['qemu'])
    with tempfile.TemporaryDirectory(prefix='control-state-') as temporary:
        pipe = Path(temporary) / 'console'
        os.mkfifo(pipe)
        wrapper = Path(temporary) / qemu.name
        wrapper.write_text(f'#!/bin/sh\nexec "{qemu}" -L "{qemu.parent.parent}/share/qemu" "$@" < "{pipe}"\n')
        wrapper.chmod(0o755)
        writer = os.open(pipe, os.O_RDWR)  # Open for both, so neither side waits or sees the end of the file.
        command = [identity['cli'], 'run', str(build), '--machine', board, '--qemu', temporary, '--sleep', 'off',
                   '--rtc', capture.RTC, '--timeout', '30', '--out', str(case / 'run'), '--script', str(case / 'steps.txt')]
        for path in sorted((case / 'config').iterdir()):
            command += ['--put', f'{path}=/.crosspoint']
        for asset, target in assets:
            command += ['--put', f'{asset}={target}']
        try:
            with (case / 'stderr.log').open('w') as errors, (case / 'stdout.jsonl').open('w') as log:
                process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=errors, text=True)

                def watch():
                    for row in process.stdout:
                        log.write(row)
                        line = lines.get(json.loads(row).get('name'))
                        if line:
                            os.write(writer, line.encode() + b'\n')

                reader = threading.Thread(target=watch)
                reader.start()
                try:
                    code = process.wait(timeout=240)
                finally:
                    process.kill()
                    reader.join()
        finally:
            os.close(writer)
    if code:
        return [f'the emulator run failed with {code}, see {case}']
    return verdict(steps, capture.records(case / 'run/console.jsonl'))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('build', type=Path)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES)
    p.add_argument('--cases', nargs='+', choices=CASES, default=list(CASES))
    p.add_argument('--jobs', type=int, default=1, help='emulators at the same time; the caller holds a slot for each')
    args = p.parse_args()
    identity = json.loads(args.emulator_identity.read_text())
    for key in ('cli', 'qemu'):
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            p.error(f'{key} identity mismatch')
    out = args.out.resolve()
    out.mkdir(parents=True)
    names = [(name, board) for board in args.machines for name in args.cases]
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(lambda n: run(*n, args.build.resolve(), identity, out), names))
    for (name, board), problems in zip(names, results):
        print(f'{board}-{name}: ' + ('; '.join(problems) if problems else 'ready'))
    capture.save(out / 'result.json', {f'{board}-{name}': problems for (name, board), problems in zip(names, results)})
    return int(any(results))


if __name__ == '__main__':
    sys.exit(main())
