#!/usr/bin/env python3
"""Pair the non-stock timeout, restart and web actions on two ui_oracle images."""
import argparse
import concurrent.futures
from contextlib import ExitStack, contextmanager, redirect_stdout
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import runpy
import socket
import subprocess
import sys
import tempfile
import time

import capture
import exercise
import fault
import fixtures
import network_heap
import opds_download
import settings_pairs
import stored_card

sys.path.insert(0, str(capture.HERE.parent / 'panel_reference'))
from reference import wire

# A Calibre upload that stops at 0 %, 40 % and 80 %. These cases are not in the inventory of select_cases.py,
# because a new member of web/ would invalidate the lane set. The card or recorded reach can select them.
BARS = tuple(f'web/{board}-o0-d{dark}-calibre-bar' for board in ('x3', 'x4') for dark in (0, 1))
UPLOAD = 'Kept bar.epub', 5000
TIMEOUT = {('x3', 'down'): 31, ('x3', 'up'): 25, ('x4', 'down'): 25, ('x4', 'up'): 31}


def image_tools():
    # Outside PlatformIO the build script also prints the development version.
    with redirect_stdout(None):
        tools = runpy.run_path(str(capture.HERE.parents[1] / 'scripts/git_branch.py'))
    return tools['loaded_digest'], tools['seal_image']


@contextmanager
def trace_build(build):
    """Give eink-qemu the whole-ELF hash it expects, only for a verified check build."""
    build = build.resolve()
    image = bytearray((build / 'firmware.bin').read_bytes())
    # The ESP app descriptor starts after the 24-byte image and 8-byte segment headers.
    if image[32 + 48:32 + 80] != b'crust-check'.ljust(32, b'\0'):
        yield build
        return

    loaded_digest, seal_image = image_tools()
    if image[32:36] != bytes.fromhex('3254cdab') or seal_image(image) != image:
        raise ValueError(f'Invalid check image in {build}')
    elf = build / 'firmware.elf'
    field = slice(32 + 144, 32 + 176)
    with elf.open('rb') as stream:
        try:
            digest = loaded_digest(stream)
        except ModuleNotFoundError as error:
            raise RuntimeError('Use Python with pyelftools, e.g. PlatformIO’s Python, to trace a check build') from error
    if image[field] != digest:
        raise ValueError(f'Check image does not match loaded sections of {elf}')

    image[field] = bytes.fromhex(capture.sha(elf))
    with tempfile.TemporaryDirectory(prefix='ui-oracle-trace-') as directory:
        staged = Path(directory)
        (staged / 'firmware.bin').write_bytes(seal_image(image))
        for name in ('firmware.elf', 'partitions.bin', 'bootloader.bin'):
            (staged / name).symlink_to(build / name)
        yield staged


def steps(name, suite):
    board = name.split('/')[1][:2]
    groups = {g['id']: g for g in suite['groups']}
    settings = dict(suite['settings'], orientation=0, screenInverted=0, sleepTimeoutMinutes=30)
    if name.startswith('timeout/'):
        key = name.rsplit('-', 1)[1]
        seq = capture.steps_for(groups['display'], board)
        seq += ['heap:entry', 'press:' + key, 'wait-quiet:1', 'shot:changed', 'press:confirm',
                'wait-quiet:2', 'shot:saved', 'heap:saved']
        return settings, 'empty', seq
    if name.startswith('wake/'):
        settings.update(sleepTimeoutMinutes=1, sleepScreen=6)
        seq = ['wait-log:Home bands=', 'wait:3'] + groups['xtc']['screens'][0]['steps']
        seq += ['wait:6', 'wait-quiet:1', 'shot:origin', 'heap:entry', 'wait-log:Auto-sleep triggered',
                'wait-log:Entering deep sleep', 'wait-quiet:1', 'shot:asleep', 'heap:sleep',
                'press:power:1500', 'wait-log:Entering activity:', 'wait:10', 'wait-quiet:2',
                'shot:wake', 'heap:wake']
        return settings, 'xtc', seq
    settings.update(clockHasBeenSynced=1, screenInverted=int('-d1-' in name))
    return settings, 'empty', [
        'ready', 'press:down', 'press:down', 'press:confirm', *['press:down'] * (name in BARS), 'press:confirm',
        'mark:scan-started',
        'wait-log:Wi-Fi bands=', 'wait-log:Wi-Fi bands=', 'wait-quiet:2', 'shot:wifi',
        'press:confirm', 'wait:8', 'wait-quiet:2', 'shot:server', 'heap:server']


def web_requests(port):
    def send(request, expect, expected_body=None):
        with socket.create_connection(('127.0.0.1', port), timeout=8) as client:
            client.sendall(request)
            if expect is None:
                # End the short PUT but keep reading until the guest closes it.
                # Otherwise the forwarder can lose the next connection before
                # the server sees it. The socket timeout also bounds this wait.
                client.shutdown(socket.SHUT_WR)
                if client.recv(1):
                    raise ValueError('Unexpected reply to the aborted PUT')
                return
            response = http.client.HTTPResponse(client)
            response.begin()
            body = response.read()
            if response.status != expect:
                raise ValueError(f'{request.splitlines()[0]}: expected {expect}, got {response.status}')
            if expected_body is not None and body != expected_body:
                raise ValueError(f'{request.splitlines()[0]}: unexpected response body')

    header = b' HTTP/1.1\r\nHost: 10.0.2.15\r\nConnection: close\r\n'
    send(b'PUT /incomplete.txt' + header + b'Content-Length: 8000\r\n\r\nabc', None)
    send(b'GET /incomplete.txt' + header + b'\r\n', 404, b'Not Found')
    for route in [b'PUT /chunk.txt', b'POST /upload']:
        send(route + header + b'Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n', 411)
        send(b'GET /chunk.txt' + header + b'\r\n', 404)


def held_upload(port, pause, *, percentages=(0, 40, 80)):
    """Send a book as Calibre does, pausing at each percentage and at the end."""
    name, total = UPLOAD
    with socket.create_connection(('127.0.0.1', port), timeout=15) as client, client.makefile('rb') as stream:
        client.sendall(b'GET / HTTP/1.1\r\nHost: 10.0.2.15:81\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n'
                       b'Sec-WebSocket-Key: MDEyMzQ1Njc4OWFiY2RlZg==\r\nSec-WebSocket-Version: 13\r\n\r\n')
        if b' 101 ' not in (status := stream.readline()):
            raise ValueError(f'WebSocket refused: {status!r}')
        while stream.readline().strip():
            pass

        def send(opcode, data):
            size = bytes([0x80 | len(data)]) if len(data) < 126 else b'\xfe' + len(data).to_bytes(2, 'big')
            client.sendall(bytes([0x80 | opcode]) + size + bytes(4) + data)  # A mask of zeros.
        send(1, f'START:{name}:{total}:/'.encode())
        opcode = 0x89  # The server can ping first. Its frames are short and have no mask.
        while opcode == 0x89:
            opcode, size = stream.read(2)
            reply = stream.read(size)
        if reply != b'READY':
            raise ValueError(f'Upload refused: {reply!r}')
        sent = 0
        # One small message for each stop: the page then paints each value once.
        for part in (*percentages, 100):
            if size := total * part // 100 - sent:
                send(2, b'x' * size)
                sent += size
            pause('done' if part == 100 else f'bar{part}')


def run_web(cmd, build, root, out, err, gdb, port, bar=False, operation=None, *, relay_port=None):
    cmd += ['--wifi', '--hold', '--hold-timeout', '85']
    # The next slots use the next HTTP ports. Keep the WebSocket ports away from them.
    forward = [(port, 80)] + [(port + 100, 81)] * bar
    env = dict(os.environ, X4NET='-nic user,model=esp32_wifi,restrict=on' + ''.join(
        f',hostfwd=tcp:127.0.0.1:{host}-:{guest}' for host, guest in forward))

    def control(action, *items):
        subprocess.run([cmd[0], action, '--session', root / 'run', *items], check=True, timeout=35)

    with ExitStack() as stack, concurrent.futures.ThreadPoolExecutor(1) as pool:
        if relay_port is not None:
            # Only the jobs fixture calls back out. Its request body can follow the headers.
            relay = Path(stack.enter_context(tempfile.TemporaryDirectory(dir='/tmp'))) / 'relay'
            relay.write_text(f'#!/bin/sh\nexec nc 127.0.0.1 {int(relay_port)}\n')
            relay.chmod(0o700)
            env['X4NET'] += f',guestfwd=tcp:10.0.2.2:{relay_port}-cmd:{relay}'
        if operation:
            worker = pool.submit(subprocess.call, cmd, stdout=out, stderr=err, env=env, timeout=240)
        else:
            worker = pool.submit(fault.run_with_breakpoint, cmd, build, root, out, err, gdb, 'wifi-scan', env=env)
        try:
            deadline = time.monotonic() + 60
            # The session file appears after the last scripted step.
            while not re.search(rb'(?:heap:|mark:heap-)server', Path(out.name).read_bytes()) or not (root / 'run/session.json').exists():
                if worker.done() or time.monotonic() >= deadline:
                    raise RuntimeError('Web server did not start')
                time.sleep(0.1)
            if bar:
                # The page paints a new value at most every five seconds. At the end it shows a notice for
                # six seconds. Wait until the notice is gone: a press during its removal can be lost.
                held_upload(port + 100, lambda stop: control(
                    'do', 'wait:16' if stop == 'done' else 'wait:6', 'wait-quiet:2', f'shot:{stop}', f'heap:{stop}'))
                # The server loop reads the keys rarely, so a short press can be lost.
                control('do', 'wait:3', 'wait-quiet:2', 'press:back:1000', 'wait:6', 'wait-quiet:2', 'shot:exit', 'heap:exit')
            else:
                (operation or web_requests)(port)
                control('do', 'wait-quiet:2', 'shot:after', 'heap:after', 'press:back',
                        'wait:6', 'wait-quiet:2', 'shot:exit', 'heap:exit')
        finally:
            if not worker.done():
                control('stop')
        if worker.result():
            raise RuntimeError(f'Web capture failed in {root}')


def sd_commands(trace):
    # Retain command arguments (sector addresses) and their original order.
    commands = [m[0].split(' latency=')[0] for m in re.finditer(r'(?:sdbus_command|ssi_sd_latency) .*', trace)]
    resets = [i for i, line in enumerate(commands) if ' CMD00 ' in line]
    if len(resets) != 2 or not any(' CMD24 ' in line for line in commands[resets[-1]:]):
        raise ValueError('Missing SD restart or wake writes')
    return commands


def observe(name, root, cli, *, check_heap=True):
    board = name.split('/')[1][:2]
    run = root / 'run'
    events = capture.records(run / 'run.jsonl')
    logs = capture.records(run / 'console.jsonl')
    shots = [(e['name'], e['pixels_sha256'], capture.activity_at(logs, e['t']))
             for e in events if e.get('step') == 'shot']
    heap = [(e['name'], e['free'], e['min_free'], e['largest']) for e in events if e.get('step') == 'heap']
    expected = [s[5:] for s in (root / 'steps').read_text().splitlines() if s.startswith('shot:')]
    if name.startswith('web/') or name == exercise.WEB:
        expected += ['bar0', 'bar40', 'bar80', 'done', 'exit'] if name in BARS else ['after', 'exit']
    if [s[0] for s in shots] != expected or any(e.get('ok') is False for e in events):
        raise ValueError(f'Incomplete capture in {root}')
    frames, _, triggers = wire(root / 'wire', 0x12 if board == 'x3' else 0x20)
    result = dict(shots=shots, triggers=triggers, wire=hashlib.sha256('\n'.join(frames).encode()).hexdigest())
    paths = []
    if name in exercise.CASES:
        marks = expected
        result.update(exercise.check(name, root, cli, shots, logs) or {})
        if name in exercise.PICTURES:
            result.update(exercise.check_picture(root, name, cli, shots, logs))
        if name == exercise.REPLAY:
            others, pictures = stored_card.split_screenshots(name, stored_card.record(root))
            if not pictures or any(path.startswith('/screenshots/') for path in others):
                raise ValueError('Missing or unexpected saved screenshot')
            result['screenshots'] = pictures
    elif name.startswith('timeout/'):
        paths = ['settings.json']
        marks = ['entry', 'saved']
        if [s[2] for s in shots[-2:]] != ['SleepTimeoutInterval', 'Settings']:
            raise ValueError(shots[-2:])
    elif name.startswith('wake/'):
        marks = ['entry', 'sleep', 'wake']
        if [s[2] for s in shots] != ['XtcReader', 'Sleep', 'XtcReader'] or not any(
                '(DSLEEP)' in e['line'] for e in logs):
            raise ValueError(f'Expected XTC deep sleep and reopen, got {shots}')
        paths = ['state.json', 'recent.json', 'xtc_4256044182/progress.bin']
        result['sd'] = sd_commands((root / 'sd.trace').read_text())
    elif name in BARS:
        marks = ['server', 'bar0', 'bar40', 'bar80', 'done', 'exit']
        pictures = [s[1] for s in shots]
        # The page without an upload comes back at the end, so six of the seven pictures are different.
        if ([s[2] for s in shots] != ['WifiSelection', *['CalibreConnect'] * 5, 'Home']
                or pictures[1] != pictures[5] or len(set(pictures)) != 6):
            raise ValueError(f'Expected Wi-Fi, the Calibre page, three bars, the page again and Home, got {shots}')
        dest = root / 'uploaded'
        subprocess.run([cli, 'sd', 'get', run / 'card.img', '/' + UPLOAD[0], dest], check=True)
        if dest.read_bytes() != b'x' * UPLOAD[1]:
            raise ValueError(f'The card has other bytes than the upload in {root}')
    else:
        marks = ['server', 'after', 'exit']
        if [s[2] for s in shots[:3]] != ['WifiSelection', 'CrossPointWebServer', 'CrossPointWebServer']:
            raise ValueError(f'Expected Wi-Fi and web server, got {shots}')
    if any(h['corrupt'] for e in events if e.get('step') == 'heap' for h in e['heaps']):
        raise ValueError(f'Corrupt heap in {root}')
    if check_heap and [h[0] for h in heap] != marks:
        raise ValueError(f'Missing heap observations in {root}')
    for path in paths:
        dest = root / ('saved-' + Path(path).name)
        subprocess.run([cli, 'sd', 'get', run / 'card.img', '/.crosspoint/' + path, dest], check=True)
        result[path] = capture.sha(dest)
        if path == 'settings.json':
            minutes = json.loads(dest.read_text())['sleepTimeoutMinutes']
            if minutes != TIMEOUT[board, name.rsplit('-', 1)[1]]:
                raise ValueError(f'{name} saved {minutes} minutes')
    capture.save(root / 'heap.json', heap)
    capture.save(root / 'result.json', result)
    return result


def run(args, build, root, identity):
    root.mkdir()
    if args.case in exercise.CASES:
        assets, sequence = exercise.prepare(args.case, root, args.port)
    else:
        settings, fixture, sequence = steps(args.case, json.loads((capture.HERE / 'screens.json').read_text()))
        assets = fixtures.prepare(root, fixture)
        for file, data in [('settings.json', settings), ('state.json', {'showBootScreen': True})]:
            capture.save(root / file, data)
            assets.append((root / file, '/.crosspoint'))
    (root / 'steps').write_text('\n'.join(sequence) + '\n')
    cmd = [identity['cli'], 'run', build, '--machine', args.case.split('/')[1][:2],
           '--qemu', Path(identity['qemu']).parent, '--sleep', 'off', '--trace', '--rtc', '2026-01-01T09:00:00',
           '--input-quiet', '200', '--timeout', '90', '--out', root / 'run', '--script', root / 'steps',
           '--qemu-arg=-plugin', f"--qemu-arg={identity['wire_plugin']},out={root}/wire"]
    if args.case.startswith('wake/'):
        cmd += ['--qemu-arg=-D', f'--qemu-arg={root}/sd.trace', '--qemu-arg=-trace',
                '--qemu-arg=sdbus_command', '--qemu-arg=-trace', '--qemu-arg=ssi_sd_latency']
    if args.case in settings_pairs.SLEEP:
        # The book cache path in recent.json includes the EPUB's FAT timestamp.
        image = root / 'input.img'
        stored_card.seed(identity['cli'], image, assets)
        cmd += ['--sd', str(image)]
    else:
        for path, target in assets:
            cmd += ['--put', f'{path}={target}']
    with (root / 'stdout').open('w') as out, (root / 'stderr').open('w') as err:
        if args.case in exercise.CASES:
            exercise.run(args, cmd, build, root, out, err, run_web)
        elif args.case.startswith('web/'):
            run_web(cmd, build, root, out, err, args.gdb, args.port, args.case in BARS)
        else:
            subprocess.run(cmd, stdout=out, stderr=err, check=True)
    return observe(args.case, root, identity['cli'])


def compare_pairs(case, take, release=False, shift=0, record=False):
    """Take one pair. Extend only a network case whose heap has a rise."""
    readings = dict(parent=[], candidate=[])
    results = dict(parent=[], candidate=[])
    network = network_heap.is_network(case)
    target = (1, 1)
    while True:
        for i in range(max(target)):
            for side, count in zip(('parent', 'candidate'), target):
                if len(readings[side]) <= i < count:
                    result, heap = take(side, i + 1)
                    results[side].append(result)
                    readings[side].append(heap)
        heap = network_heap.judge(readings['parent'], readings['candidate'], network, shift, release, record)
        if heap['action'] != 'more' or tuple(heap['next']) == target:
            break
        target = tuple(heap['next'])
    first = results['parent'][0]
    differences = {side: sorted({k for result in results[side] for k in first if first[k] != result[k]})
                   for side in results}
    return differences, heap


def main():
    guards = json.loads((capture.HERE / 'guards.json').read_text())
    p = argparse.ArgumentParser(description=__doc__)
    fixed = [n for n in guards if n.startswith(('timeout/', 'wake/', 'web/'))]
    p.add_argument('case', choices=[*fixed, *BARS, *exercise.CASES])
    p.add_argument('parent', type=Path)
    p.add_argument('candidate', type=Path)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--gdb', type=Path)
    p.add_argument('--slot', type=int, help='emulator slot number, for a separate web port (default: $EMULATOR_SLOT or 1)')
    tier = p.add_mutually_exclusive_group()
    tier.add_argument('--release', action='store_true', help='take three heap readings per build in network cases')
    tier.add_argument('--record', action='store_true', help='unit tier and join: report network heap marks, never fail them')
    p.add_argument('--heap-shift', type=int, default=0, help='explained constant heap change in bytes')
    args = p.parse_args()
    try:
        args.port = opds_download.resolve_port(slot=args.slot)
    except ValueError as error:
        p.error(str(error))
    if (args.case.startswith('web/') or args.case in (*exercise.ENDPOINTS, exercise.SHORT, *exercise.PICTURES)) and not args.gdb:
        p.error(f'{args.case} requires --gdb')
    identity = json.loads(args.emulator_identity.read_text())
    for key in ['cli', 'qemu', 'wire_plugin']:
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            p.error(f'{key} identity mismatch')
    args.out = args.out.resolve()
    args.out.mkdir(parents=True)
    builds = dict(parent=args.parent.resolve(), candidate=args.candidate.resolve())

    def take(side, number):
        root = args.out / (side if number == 1 else f'{side}-{number}')
        result = run(args, staged[builds[side]], root, identity)
        heap = network_heap.read(root, builds[side] / 'firmware.elf')
        if heap.peaks is None:
            raise ValueError(f'Missing allocation trace in {root}')
        return result, heap

    with ExitStack() as stack:
        staged = {build: stack.enter_context(trace_build(build)) for build in set(builds.values())}
        differences, heap = compare_pairs(args.case, take, args.release, args.heap_shift, args.record)
    capture.save(args.out / 'heap-verdict.json', heap)
    print('Strict differences', differences['candidate'], 'parent against itself', differences['parent'], 'in', args.out)
    network_heap.report(args.case, heap)
    return bool(differences['candidate'] or differences['parent'] or heap['action'] not in ('accept', 'record'))


if __name__ == '__main__':
    sys.exit(main())
