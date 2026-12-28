#!/usr/bin/env python3
"""Pace one public font in guest time and compare every panel refresh with CrossPoint."""

import argparse
import gzip
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import re
import struct
import subprocess
import threading
import time
import zlib

import capture
import exercise
import guard_pair
import opds_download
import receipts
import stored_card

FONT = 'NotoSansHebrew_14.cpfont'
BLOCKS = 45
# Ten blocks are just over the paint interval. Stay clear of the millisecond boundary.
PERIOD_NS = 520_000_000


def fixture():
    return gzip.decompress((capture.HERE.parent / 'text_golden/fonts/NotoSansHebrew_14.cpfont.gz').read_bytes())


def redirect(image, root, port, gdb):
    # The published BIN has no ELF. Resolve the one URL from its ESP segment header.
    pattern, path = exercise.ENDPOINTS[exercise.FONT]
    data = image.read_bytes()
    matches = []
    pos = 24
    for _ in range(data[1]):
        base, length = struct.unpack_from('<II', data, pos)
        pos += 8
        matches.extend((base + m.start(), m.group()) for m in re.finditer(pattern, data[pos:pos + length]))
        pos += length
    (address, old), = matches
    new = f'http://10.0.2.2:{port}{path}'.encode() + b'\0'
    if len(new) > len(old):
        raise ValueError('Loopback URL does not fit')
    script = root / 'url.gdb'
    script.write_text(f"""set pagination off
set confirm off
set architecture riscv:rv32
target remote {root}/gdb
python
guest = gdb.selected_inferior()
if bytes(guest.read_memory({address}, {len(old)})) != {old!r}:
    raise gdb.GdbError("Unexpected font URL")
guest.write_memory({address}, {new!r})
if bytes(guest.read_memory({address}, {len(new)})) != {new!r}:
    raise gdb.GdbError("Failed to redirect font URL")
end
detach
quit
""")
    subprocess.run([gdb, '--batch', '-x', script], check=True, timeout=20)


def handler(root, port):
    body = fixture()
    family = dict(name='NotoSansHebrew', description='Public fixture', scripts=[],
                  files=[dict(name=FONT, size=len(body), crc32=zlib.crc32(body))])
    manifest = dict(version=1, baseUrl=f'http://10.0.2.2:{port}/', scriptGroups=[], families=[family])
    routes = {'/fonts.json': json.dumps(manifest).encode(), '/' + FONT: body}

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path not in routes:
                return self.send_error(404)
            payload = routes.pop(self.path)
            self.send_response_only(200)
            self.send_header('Content-Length', str(len(payload)))
            self.send_header('Connection', 'close')
            self.end_headers()
            if self.path == '/fonts.json':
                self.wfile.write(payload)
                return
            with opds_download.guest_monitor(root / 'qmp') as query, (root / 'blocks').open('x') as log:
                def now():
                    return query('qom-get', path='/objects/eink-clock', property='ns')

                start = now()
                for i in range(BLOCKS):
                    while (stamp := now()) < start + i * PERIOD_NS:
                        time.sleep(.001)
                    part = payload[len(payload) * i // BLOCKS:len(payload) * (i + 1) // BLOCKS]
                    self.wfile.write(part)
                    print(i, stamp, len(part), file=log, flush=True)

    return Handler


def record(args, port):
    root = args.out.resolve()
    root.mkdir()
    run = root / 'run'
    identity = json.loads(args.emulator_identity.read_text())
    cli = identity['cli']
    assets, steps = exercise.prepare(exercise.FONT, root, port)
    qemu = ['-plugin', f"{identity['wire_plugin']},out={root}/wire",
            '-gdb', f'unix:{root}/gdb,server=on,wait=off', '-qmp', f'unix:{root}/qmp,server=on,wait=off']
    if args.machine == 'x3':
        qemu += ['-trace', 'uc8279_refresh', '-D', str(root / 'panel.trace')]
    cmd = [cli, 'run', args.image, '--elf', 'none', '--machine', args.machine,
           '--qemu', Path(identity['qemu']).parent, '--sleep', 'off', '--input-quiet', '0',
           '--timeout', '90', '--out', run, '--wifi', '--hold', '--hold-timeout', '130']
    for source, dest in assets:
        cmd += ['--put', f'{source}={dest}']
    cmd += ['--qemu-arg=' + a for a in qemu] + ['wait:10', 'wait-quiet:2', 'shot:home']
    env = opds_download.loopback_env(port, root, stream=True)
    with HTTPServer(('127.0.0.1', port), handler(root, port)) as server, (root / 'stdout').open('w') as out:
        def control(*actions):
            subprocess.run([cli, 'do', '--session', run, *actions], check=True, timeout=100, stdout=out)

        proc = subprocess.Popen(cmd, env=env, stdout=out)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            end = time.monotonic() + 60
            while not (run / 'session.json').exists() or '"home"' not in (root / 'stdout').read_text():
                if proc.poll() is not None or time.monotonic() >= end:
                    raise RuntimeError(f'Guest did not reach Home in {root}')
                time.sleep(.05)
            redirect(args.image, root, port, args.gdb)
            navigation = steps[1:steps.index('wait-log:Downloaded .* bytes')]
            control(*(action for key in navigation for action in (key, 'wait:1.3')),
                    'wait:10', 'wait-quiet:2', 'mark:fonts', 'shot:fonts')
            control('press:confirm', 'wait:3', 'shot:progress', 'wait:25',
                    'wait-quiet:2', 'mark:finished', 'shot:finished')
        finally:
            if proc.poll() is None:
                # The CLI's stop command waits for its target PID to disappear.
                with subprocess.Popen([cli, 'stop', '--session', run]) as stop:
                    proc.wait(timeout=20)
                    if stop.wait(timeout=20):
                        raise RuntimeError(f'Could not stop {run}')
            server.shutdown()
            thread.join()
        if proc.returncode:
            raise RuntimeError(f'Emulator exited with {proc.returncode}')


def observations(root):
    records = capture.records(root / 'run/run.jsonl')
    start, end = [r['panel_refreshes'] for r in records if r.get('step') == 'mark']
    if end - start != 8:
        raise ValueError(f'{root}: expected 8 refreshes from Confirm to finished, got {end - start}')
    shots = {r['name']: r for r in records if r.get('step') == 'shot'}
    blocks = [list(map(int, line.split())) for line in (root / 'blocks').read_text().splitlines()]
    font = fixture()
    if len(blocks) != BLOCKS or sum(row[2] for row in blocks) != len(font):
        raise ValueError(f'{root}: incomplete download')
    jitter = max(abs(t - blocks[0][1] - i * PERIOD_NS) for i, t, _ in blocks)
    if jitter > 100_000_000:
        raise ValueError(f'{root}: pacing missed a deadline by {jitter} ns')
    card = stored_card.record(root)
    if card.get('/.fonts/NotoSansHebrew/' + FONT) != hashlib.sha256(font).hexdigest():
        raise ValueError(f'{root}: wrong or missing font')

    # Compare every plane and the commands driving it, including the five transient
    # progress pictures that the emulator's sampled PNG frames can miss.
    x3 = shots['finished']['size'] == [528, 792]
    trigger = 0x12 if x3 else 0x20
    rows, _, count = guard_pair.wire(root / 'wire', trigger)
    indices = [i for i, line in enumerate(rows) if line.startswith(f'{trigger:02x} ')]
    if len(indices) != count or count != end:
        raise ValueError(f'{root}: wire and panel counts disagree')
    if x3:
        waves = [line for line in (root / 'panel.trace').read_text().splitlines()
                 if line.startswith('uc8279_refresh ')]
        fast = 'uc8279_refresh frames vcom=19 ww=19 bw=19 wb=19 bb=19 pll=0x09 busy_ms=383'
        if waves[start:end] != [fast] * 8:
            raise ValueError(f'{root}: expected eight UC8279 FAST refreshes')
    else:
        # SSD1677 Display Update Control 2, DC-tagged data byte 0xfc.
        fast = '- 1 ' + hashlib.sha256(bytes([1, 0xfc])).hexdigest()
        if any(not rows[i-2].startswith('22 ') or rows[i-1] != fast for i in indices[start:end]):
            raise ValueError(f'{root}: expected eight SSD1677 FAST refreshes')
    print(f'{root}: 45 blocks, maximum jitter {jitter / 1e6:.1f} ms, 8 FAST')
    return dict(panel=rows[indices[start - 1] + 1:], card=card,
                shots=[shots[name]['pixels_sha256'] for name in ('fonts', 'progress', 'finished')])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    run = commands.add_parser('capture')
    run.add_argument('image', type=Path)
    run.add_argument('out', type=Path)
    run.add_argument('--emulator-identity', type=Path, required=True)
    run.add_argument('--gdb', required=True)
    run.add_argument('--machine', choices=('x3', 'x4'), default='x3')
    compare = commands.add_parser('compare')
    compare.add_argument('published', type=Path)
    compare.add_argument('candidate', type=Path)
    args = parser.parse_args()
    if args.command == 'capture':
        with receipts.slot(range(1, receipts.POOL + 1)) as slot:
            record(args, 29500 + slot)
    else:
        expected = observations(args.published)
        actual = observations(args.candidate)
        for key in expected:
            if actual[key] != expected[key]:
                raise ValueError(f'{key} differs from the published image')


if __name__ == '__main__':
    main()
