#!/usr/bin/env python3
"""Count the panel refreshes of a real OPDS download in the pinned eink-qemu.

The emulator joins its first open virtual AP and fetches a synthetic Atom
feed from a loopback server on this host (10.0.2.2 in the guest). The
script opens the feed, opens Details on its one book and confirms. Each
case counts the refreshes while Details opens (cover fetch) and from that
Confirm until the transfer has ended, and compares them with the step 31
native browser (cf3fec430). For a book that is the download picture, one
progress picture and the reloaded list. No device, account or public
network is used; the credentials are synthetic. Run alone, under the
emulator lock.
"""
import argparse
import io
import json
import subprocess
import sys
import threading
import zipfile
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import capture  # noqa: E402
import fault  # noqa: E402

PORT = 18832
BOOK = '/Oracle.epub'
LICENSE = '/Oracle.lcpl'
COVER = '/cover.png'
EPUB_TYPE = 'application/epub+zip'
LCP_TYPE = 'application/vnd.readium.lcp.license.v1.0+json'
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
    'opds.json': {'servers': [{'name': 'Local Books', 'url': f'http://10.0.2.2:{PORT}/opds'}]},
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


def serve(case, calls, epub):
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
                # About four seconds, so Back lands during the transfer.
                import time
                try:
                    for at in range(0, len(body), 1024):
                        self.wfile.write(body[at:at + 1024])
                        self.wfile.flush()
                        time.sleep(0.03)
                except (BrokenPipeError, ConnectionResetError):
                    pass  # the cancel closed the connection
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
                return self.reply(200, epub + bytes(128 * 1024), EPUB_TYPE)
            if self.path == BOOK:
                return self.reply(200, epub, EPUB_TYPE)
            return self.reply(404)

        def log_message(self, *args):
            pass

    server = HTTPServer(('127.0.0.1', PORT), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def steps(case):
    script = (HERE / 'opds_download.steps').read_text().splitlines()
    if case == 'cancel':
        confirm = script.index('mark:before-downloaded') + 2
        assert script[confirm] == 'press:confirm'
        script[confirm + 1:confirm + 1] = ['wait:2', 'press:back:3000']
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


def run(build, identity, out, machine, dark, case, gdb):
    """Returns the refreshes while Details opens and from its Confirm to
    the end of the transfer."""
    out.mkdir(parents=True, exist_ok=False)
    config = out / 'config'
    config.mkdir()
    for name, value in CONFIG.items():
        if name == 'settings.json':
            value = dict(value, screenInverted=dark)
        if name == 'opds.json' and case == 'sign-in':
            value = {'servers': [dict(value['servers'][0], username='reader', password='fixture')]}
        capture.save(config / name, value)
    (out / 'steps.txt').write_text(steps(case))
    cmd = [identity['cli'], 'run', str(build), '--machine', machine, '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--ready-timeout', '60', '--out', str(out / 'run'), '--script', str(out / 'steps.txt'),
           '--wifi']
    for path in sorted(config.iterdir()):
        cmd += ['--put', f'{path}=/.crosspoint']
    calls, epub = [], book()
    server = serve(case, calls, epub)
    try:
        with (out / 'run.log').open('w') as log, (out / 'stderr.log').open('w') as err:
            code = fault.run_with_breakpoint(cmd, build, out, log, err, gdb, 'wifi-scan')
    finally:
        server.shutdown()
        server.server_close()
    if code:
        raise RuntimeError(f'{machine}: emulator exit {code}, see {out}')
    if calls != CALLS[case]:
        raise RuntimeError(f'{machine} {case}: unexpected requests {calls}, see {out}')
    console = (out / 'run' / 'console.jsonl').read_text()
    if 'Starting NTP' in console:
        raise RuntimeError(f'{machine} {case}: an NTP request ran, see {out}')
    if case in ('book', 'cover', 'sign-in') and f'Downloaded {len(epub)} bytes' not in console:
        raise RuntimeError(f'{machine} {case}: the book was not downloaded, see {out}')
    if case == 'cancel' and 'Downloaded' in console:
        raise RuntimeError(f'{machine} {case}: Back did not cancel the transfer, see {out}')
    marks = {t['name']: t['panel_refreshes'] for t in capture.records(out / 'run' / 'run.jsonl')
             if t.get('step') == 'mark'}
    return (marks['after-details'] - marks['before-details'],
            marks['after-downloaded'] - marks['before-downloaded'])


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=['x3', 'x4'], default=['x3', 'x4'])
    p.add_argument('--dark', nargs='+', type=int, choices=[0, 1], default=[0, 1])
    p.add_argument('--cases', nargs='+', choices=list(CASES), default=list(CASES))
    p.add_argument('--report', action='store_true', help='print the counts without comparing them')
    p.add_argument('--gdb', type=Path,
                   default=Path.home() / '.platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb')
    args = p.parse_args()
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
                counts = run(build, identity, args.out.resolve() / name, machine, dark, case, args.gdb)
                print(f'{name}: refreshes while Details opens {counts[0]}, from Confirm {counts[1]}'
                      f' (cf3fec430: {CASES[case][0]}, {CASES[case][1]})', flush=True)
                failed |= not args.report and counts != CASES[case]
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
