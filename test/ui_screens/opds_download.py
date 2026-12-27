#!/usr/bin/env python3
"""Count the panel refreshes of a real OPDS download in the pinned eink-qemu.

The emulator joins its first open virtual AP and fetches a synthetic Atom
feed from a loopback server on this host (10.0.2.2 in the guest). The
script opens the feed, opens Details on its one book and confirms. Each
case counts the refreshes while Details opens (cover fetch) and from that
Confirm until the transfer has ended, and compares them with the step 31
native browser (cf3fec430). For a book that is the download picture, one
progress picture and the reloaded list. No device, account or public
network is used. The credentials are synthetic. Use eink-qemu 0.10.1 or
later. Hold one emulator slot per run and pass its number with --slot.
Runs in different slots can go on at the same time.
"""
import argparse
import errno
import io
import json
import os
import re
import socket
import sys
import tempfile
import threading
import time
import zipfile
from contextlib import contextmanager
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import capture  # noqa: E402
import fault  # noqa: E402
from lane_kit.B.E.fat35 import files35  # noqa: E402

BOOK = '/Oracle.epub'
LICENSE = '/Oracle.lcpl'
COVER = '/cover.png'
EPUB_TYPE = 'application/epub+zip'
LCP_TYPE = 'application/vnd.readium.lcp.license.v1.0+json'
SUCCESSFUL_DOWNLOADS = ('book', 'cover', 'sign-in')
# Refreshes of cf3fec430 on X3 and X4 in both polarities: (Details opening,
# Confirm to the end of the transfer).
CASES = {
    'book': (2, 3),
    'cover': (2, 3),
    'license': (2, 2),
    'sign-in': (2, 4),
    'cancel': (2, 5),
    'failed': (2, 2),
}
# The port is stored in opds.json. Keep it fixed so both sides have equal
# file sizes and comparable heap readings.
DEFAULT_PORT = 18080
PORT_ENV = 'OPDS_PORT'
SLOT_ENV = 'EMULATOR_SLOT'


def resolve_port(port=None, slot=None):
    """Use the same one-based slot on both sides of a comparison."""
    raw = port if port is not None else os.environ.get(PORT_ENV, DEFAULT_PORT)
    try:
        value = int(raw)
    except (TypeError, ValueError):
        raise ValueError(f'OPDS port must be an integer, got {raw!r}') from None
    if not 1 <= value <= 65535:
        raise ValueError(f'OPDS port must be between 1 and 65535, got {value}')
    slot = slot if slot is not None else os.environ.get(SLOT_ENV, 1)
    try:
        number = int(slot)
    except (TypeError, ValueError):
        raise ValueError(f'Emulator slot must be an integer, got {slot!r}') from None
    if number < 1:
        raise ValueError(f'Emulator slot must be positive, got {number}')
    result = value + number - 1
    if result > 65535:
        raise ValueError(f'OPDS port {result} for slot {number} exceeds 65535')
    return result


def feed(case):
    href, kind = (LICENSE, LCP_TYPE) if case == 'license' else (BOOK, EPUB_TYPE)
    cover = f'<link href="{COVER}" type="image/png" rel="http://opds-spec.org/image"/>' if case == 'cover' else ''
    return ('<?xml version="1.0" encoding="UTF-8"?><feed xmlns="http://www.w3.org/2005/Atom">'
            '<title>Local Books</title><id>urn:local</id><updated>2024-01-01T01:00:00Z</updated>'
            '<entry><title>Oracle</title><author><name>Public Author</name></author>'
            '<id>urn:fixture:oracle</id><updated>2024-01-01T02:00:00Z</updated>'
            f'<summary>Local emulator fixture.</summary>{cover}'
            f'<link href="{href}" type="{kind}" rel="http://opds-spec.org/acquisition"/>'
            '</entry></feed>').encode()


def png(width=60, height=90):
    """A plain gray PNG cover."""
    import struct
    import zlib

    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    rows = b''.join(b'\0' + bytes([128]) * width for _ in range(height))
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 0, 0, 0, 0)) +
            chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b''))


CONFIG = {
    # A synced clock: no NTP request during the run.
    'settings.json': {'language': 'EN', 'fontFamily': 1, 'fontSize': 16, 'sdFontFamilyName': '',
                      'sleepTimeoutMinutes': 30, 'frontButtonFollowOrientation': 0, 'textAntiAliasing': 1,
                      'readerMenuStyle': 0, 'screenInverted': 0, 'orientation': 0, 'clockHasBeenSynced': 1},
    'state.json': {'showBootScreen': True},
}


def book():
    """A small synthetic EPUB with fixed timestamps."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w') as z:
        def put(name, text, method=zipfile.ZIP_DEFLATED):
            z.writestr(zipfile.ZipInfo(name, (2024, 1, 1, 0, 0, 0)), text, compress_type=method)
        put('mimetype', 'application/epub+zip', zipfile.ZIP_STORED)
        put('META-INF/container.xml',
            '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
            '<rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/>'
            '</rootfiles></container>')
        put('content.opf',
            '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
            '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:fixture:oracle'
            '</dc:identifier><dc:title>Oracle</dc:title><dc:creator>Public Author</dc:creator>'
            '<dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" '
            'media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>')
        put('c.xhtml', '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>Oracle'
            '</title></head><body><p>Local emulator fixture.</p></body></html>')
    return out.getvalue()


def send_cancel_body(writer, body, now, back):
    """Stop at the first byte that triggers the second progress paint."""
    # State::progress redraws at the first read, then after 5 percentage
    # points or 5 s. Fragmentation cannot cross 5% before the last byte.
    writer.write(body[:1024])
    deadline = now() + 800_000_000
    while now() < deadline:
        time.sleep(0.001)
    at = (len(body) + 19) // 20
    writer.write(body[1024:at])
    deadline = now() + 5_000_000_000
    while not back():
        if now() >= deadline:
            raise RuntimeError('Missing Back during the second progress paint')
        time.sleep(0.001)
    # Only new reads run the firmware's button poll. Keep those reads
    # small enough to stay below the next progress threshold.
    for _ in range(30):
        try:
            writer.write(body[at:at + 64])
        except (BrokenPipeError, ConnectionResetError):
            return
        at += 64
        deadline = now() + 100_000_000
        while now() < deadline:
            time.sleep(0.001)  # Limit polling only. Do not catch up with a burst.
    raise RuntimeError('Guest did not close the cancelled download')


@contextmanager
def guest_monitor(monitor):
    """Use a separate QMP connection so the CLI keeps its own event stream."""
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(5)
        sock.connect(str(monitor))
        with sock.makefile('rb') as events:
            def query(command, **arguments):
                sock.sendall(json.dumps(dict(execute=command, arguments=arguments)).encode() + b'\n')
                while True:
                    result = json.loads(events.readline())
                    if 'error' in result:
                        raise RuntimeError(f"QMP {command}: {result['error']}")
                    if 'event' not in result:
                        return result['return']

            if 'QMP' not in json.loads(events.readline()):
                raise RuntimeError('Missing QMP greeting')
            query('qmp_capabilities')
            yield query


def wait_for_download_paint(log):
    """A fast GET can beat the initial paint and merge progress with reload."""
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if b'mark:download-painted' in log.read_bytes():
            return
        time.sleep(0.005)
    raise RuntimeError('Missing download paint before the book reply')


def serve(case, calls, epub, monitor, log, port=None):
    if port is None:
        port = resolve_port()
    if not 1 <= port <= 65535:
        raise ValueError(f'Invalid OPDS fixture port {port}')

    class Server(HTTPServer):
        # BaseServer otherwise only prints handler exceptions on its thread.
        error = None

        def handle_error(self, request, client_address):
            if self.error is None:
                self.error = sys.exc_info()[1]

    class Handler(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def reply(self, status, body=b'', kind='text/plain', headers=()):
            self.send_response_only(status)
            self.send_header('Content-Type', kind)
            for key, value in headers:
                self.send_header(key, value)
            self.send_header('Connection', 'close')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            if case == 'cancel' and self.path == BOOK:
                with guest_monitor(monitor) as query:
                    def now():
                        return query('qom-get', path='/objects/eink-clock', property='ns')

                    def back():
                        # Both C3 machines expose the same key device.
                        return query('qom-get', path='/machine/x3-keys', property='back')

                    send_cancel_body(self.wfile, body, now, back)
            else:
                self.wfile.write(body)

        def do_GET(self):
            calls.append(self.path)
            if self.path == '/opds':
                return self.reply(200, feed(case), 'application/atom+xml')
            if self.path == COVER and case == 'cover':
                return self.reply(200, png(), 'image/png')
            if self.path == BOOK and case == 'failed':
                return self.reply(500)
            if self.path == BOOK and case == 'sign-in' and calls.count(BOOK) < 3:
                # The transfer and the sign-in probe get a challenge; the
                # retry gets the book.
                return self.reply(401, headers=[('WWW-Authenticate', 'Basic realm="fixture"')])
            if self.path == BOOK and case == 'cancel':
                wait_for_download_paint(log)
                return self.reply(200, epub + bytes(128 * 1024), EPUB_TYPE)
            if self.path == BOOK:
                return self.reply(200, epub, EPUB_TYPE)
            return self.reply(404)

        def log_message(self, *args):
            pass

    try:
        server = Server(('127.0.0.1', port), Handler)
    except OSError as exc:
        if exc.errno == errno.EADDRINUSE:
            raise RuntimeError(
                f'OPDS fixture port {port} on 127.0.0.1 is busy (address already in use); '
                f'stop the process using it or choose another port with --port or {PORT_ENV}') from exc
        raise RuntimeError(f'Cannot bind OPDS fixture server on 127.0.0.1:{port}: {exc}') from exc
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def steps(case):
    script = (HERE / 'opds_download.steps').read_text().splitlines()
    reload = script.index('wait-log:wolfSSL GET: .*/opds')
    if case == 'cancel':
        paint = 'wait-log:OpdsBookBrowser bands='
        script[reload:reload] = [paint, 'mark:download-painted', paint, paint, 'press:back:1000']
    elif case in ('failed', 'license'):
        script[reload] = 'wait-log:' + ('Download failed:' if case == 'failed' else 'LCP license fetch failed')
    return '\n'.join(script) + '\n'


# The requests each case makes, in order.
CALLS = {
    'book': ['/opds', BOOK, '/opds'],
    'cover': ['/opds', COVER, BOOK, '/opds'],
    'license': ['/opds', LICENSE],
    'sign-in': ['/opds', BOOK, BOOK, BOOK, '/opds'],
    'cancel': ['/opds', BOOK, '/opds'],
    'failed': ['/opds', BOOK],
}


def loopback_env(port, work, *, stream):
    """Allow only the fixture port. A relay keeps the guest running during body I/O."""
    env = os.environ.copy()
    if stream:
        relay = Path(work) / 'relay'
        relay.write_text(f'#!/bin/sh\nexec nc 127.0.0.1 {int(port)}\n')
        relay.chmod(0o700)
        target = f'cmd:{relay}'
    else:
        target = 'guest-http'
    env['X4NET'] = f'-nic user,model=esp32_wifi,restrict=on,guestfwd=tcp:10.0.2.2:{port}-{target}'
    return env


def network_env(case, port, work):
    return loopback_env(port, work, stream=case == 'cancel')


def run(build, identity, out, machine, dark, case, gdb, port=None):
    """Returns the refreshes while Details opens and from its Confirm to
    the end of the transfer."""
    version = identity.get('release_version', '')
    if not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version) or tuple(map(int, version.split('.'))) < (0, 10, 1):
        raise ValueError(f'OPDS requires eink-qemu 0.10.1 or later for guest-http, got {version or "unknown"}')
    if port is None:
        port = resolve_port()
    out.mkdir(parents=True, exist_ok=False)
    config = out / 'config'
    config.mkdir()
    for name, value in CONFIG.items():
        if name == 'settings.json':
            value = dict(value, screenInverted=dark)
        capture.save(config / name, value)
    (out / 'steps.txt').write_text(steps(case))
    cmd = [identity['cli'], 'run', str(build), '--machine', machine, '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--ready-timeout', '60', '--out', str(out / 'run'), '--script', str(out / 'steps.txt'),
           '--wifi']
    calls, epub = [], book()
    with tempfile.TemporaryDirectory(prefix='opds-') as tmp:
        monitor = Path(tmp) / 'clock.sock'
        if case == 'cancel':
            cmd += ['--qemu-arg=-qmp', f'--qemu-arg=unix:{monitor},server=on,wait=off']
        server = serve(case, calls, epub, monitor, out / 'run.log', port)
        try:
            entry = dict(name='Local Books', url=f'http://10.0.2.2:{port}/opds')
            if case == 'sign-in':
                entry.update(username='reader', password='fixture')
            capture.save(config / 'opds.json', dict(servers=[entry]))
            for path in sorted(config.iterdir()):
                cmd += ['--put', f'{path}=/.crosspoint']
            with (out / 'run.log').open('w') as log, (out / 'stderr.log').open('w') as err:
                code = fault.run_with_breakpoint(cmd, build, out, log, err, gdb, 'wifi-scan',
                                                 env=network_env(case, port, tmp))
        finally:
            server.shutdown()
            server.server_close()
    if server.error:
        raise RuntimeError(f'{machine} {case}: fixture server failed, see {out}') from server.error
    if code:
        raise RuntimeError(f'{machine}: emulator exit {code}, see {out}')
    if calls != CALLS[case]:
        raise RuntimeError(f'{machine} {case}: unexpected requests {calls}, see {out}')
    console = (out / 'run' / 'console.jsonl').read_text()
    if 'Starting NTP' in console:
        raise RuntimeError(f'{machine} {case}: an NTP request ran, see {out}')
    if case in SUCCESSFUL_DOWNLOADS and f'Downloaded {len(epub)} bytes' not in console:
        raise RuntimeError(f'{machine} {case}: the book was not downloaded, see {out}')
    if case == 'cancel' and 'Downloaded' in console:
        raise RuntimeError(f'{machine} {case}: Back did not cancel the transfer, see {out}')
    files = {path: sha256(data).hexdigest() for path, data, _ in files35(out)}
    if '/.crosspoint/opds.json' not in files:
        raise RuntimeError(f'{machine} {case}: missing final OPDS card, see {out}')
    capture.save(out / 'files.json', files)
    marks = {t['name']: t['panel_refreshes'] for t in capture.records(out / 'run' / 'run.jsonl')
             if t.get('step') == 'mark'}
    return (marks['after-details'] - marks['before-details'],
            marks['after-downloaded'] - marks['before-downloaded'])


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES)
    p.add_argument('--dark', nargs='+', type=int, choices=[0, 1], default=[0, 1])
    p.add_argument('--cases', nargs='+', choices=list(CASES), default=list(CASES))
    p.add_argument('--report', action='store_true', help='print the counts without comparing them')
    p.add_argument('--port', type=int, default=None,
                   help=f'fixture port for slot 1 '
                        f'(default: ${PORT_ENV} or {DEFAULT_PORT})')
    p.add_argument('--slot', type=int,
                   help=f'add the emulator slot number minus one to the port (default: ${SLOT_ENV} or 1)')
    p.add_argument('--gdb', type=Path,
                   default=Path.home() / '.platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb')
    args = p.parse_args()
    try:
        port = resolve_port(args.port, args.slot)
    except ValueError as exc:
        p.error(str(exc))
    identity = json.loads(args.emulator_identity.read_text())
    for key in ['cli', 'qemu']:
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    build = args.build.resolve()
    failed = False
    for case in args.cases:
        for machine in args.machines:
            for dark in args.dark:
                name = f'{case}-{machine}-d{dark}'
                counts = run(build, identity, args.out.resolve() / name, machine, dark, case, args.gdb, port)
                print(f'{name}: refreshes while Details opens {counts[0]}, from Confirm {counts[1]}'
                      f' (cf3fec430: {CASES[case][0]}, {CASES[case][1]})', flush=True)
                failed |= not args.report and counts != CASES[case]
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
