"""Reader sync and notes on X3. Reserve one emulator slot before running."""
import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import threading
from tempfile import TemporaryDirectory

import capture
import fixtures
import network_heap
import opds_download
from session_clock import RTC, mask, session_bytes, session_trace_args

CASES = ('first', 'pull', 'push', 'server-ahead', 'device-ahead', 'unauthorized',
         'server-error', 'truncated', 'bad-json', 'timeout', 'offline', 'sleep',
         'notes', 'vocabulary', 'recover', 'login', 'signup', 'binary', 'edit')
ERRORS = {'unauthorized': (401, b'{}'), 'server-error': (503, b'{}'),
          'truncated': (200, b'{"percentage":'), 'bad-json': (200, b'{!}')}
AP = 'PICSimLabWifi'


def response(case, method, path, data):
    if path == '/users/auth':
        return 401, b'{}'
    if path == '/users/create':
        return 201, b'{}'
    if path.startswith('/syncs/progress/'):
        if case in ERRORS:
            return ERRORS[case]
        if case in ('first', 'notes', 'sleep', 'binary'):
            return 404, b'{}'
        ahead = case in ('pull', 'server-ahead')
        position = dict(percentage=0.95 if ahead else 0.0, device='Fixture', device_id='other',
                        progress=f'/body/DocFragment[{2 if ahead else 1}]/body/p[1]/text().0')
        return 200, json.dumps(position).encode()
    if method == 'GET' and path.startswith(('/api/v1/bookmarks/', '/api/v1/clippings/')):
        return 200, b'{"sync_version":2,"cursor":0,"more":false,"items":[]}'
    if path == '/api/v1/stats/sessions':
        ids = [row['session_id'] for row in json.loads(data)['items']]
        return 200, json.dumps(dict(accepted_session_ids=ids)).encode()
    if method == 'PUT':
        return 200, b'{"accepted":1}'
    raise ValueError((method, path))


@contextmanager
def serve(port, case, calls):
    done = threading.Event()
    errors = []

    class Handler(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def request_sync(self):
            try:
                self.connection.settimeout(3)
                size = int(self.headers.get('Content-Length', 0))
                data = self.rfile.read(size)
                if len(data) != size:
                    raise ValueError('incomplete request')
                calls.append(dict(method=self.command, path=self.path, headers=list(self.headers.raw_items()),
                                  body=data.decode()))
                if case == 'timeout':
                    done.wait(90)
                    return
                status, body = response(case, self.command, self.path, data)
                self.send_response_only(status)
                self.send_header('Content-Type', 'application/json')
                self.send_header('Connection', 'close')
                self.send_header('Content-Length', str(len(body) + (10 if case == 'truncated' else 0)))
                self.end_headers()
                self.wfile.write(body)
            except Exception as error:
                errors.append(error)
                self.close_connection = True

        do_GET = do_PUT = do_POST = request_sync

        def log_message(self, *args):
            pass

    with HTTPServer(('127.0.0.1', port), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, args=(0.05,))
        thread.start()
        try:
            yield server.server_port
        finally:
            done.set()
            server.shutdown()
            thread.join()
    if errors:
        raise errors[0]


def steps(case, heap=False):
    lines = ['ready', 'press:confirm', 'press:confirm', 'wait-log:Page render', 'wait-quiet:2']

    def menu(button, n):
        lines.append('press:confirm')
        lines.extend([f'press:{button}'] * n)
        lines.append('press:confirm')

    def shot(name):
        lines.extend(['wait-quiet:2', 'shot:' + name, 'mark:' + name])

    if case == 'edit':
        lines = ['ready', 'press:up', 'press:confirm', *(['press:down'] * 5), 'press:confirm',
                 'press:down', 'press:down', 'press:confirm', 'press:confirm', 'press:confirm']
        shot('username')
        lines.extend(['press:up', 'press:left', 'press:confirm'])
    elif case in ('login', 'signup'):
        # Visit KOReader Settings, toggle document matching, then test the account.
        lines = ['ready', 'press:up', 'press:confirm', *(['press:down'] * 5), 'press:confirm',
                 'press:down', 'press:down', 'press:confirm', *(['press:down'] * 6), 'press:confirm']
        shot('settings')
        lines.extend(['press:down'] * (6 if case == 'login' else 5))
        lines.extend(['press:confirm', 'wait-log:' + ('Auth' if case == 'login' else 'Create user') + ' response'])
    elif case in ('vocabulary', 'recover'):
        menu('down', 5)
        lines.extend(['press:confirm'] * 2)
    elif case in ('sleep', 'binary'):
        lines.extend(['wait:12', 'press:down', 'wait-log:Page render', 'press:power:1600',
                      'wait-log:Entering deep sleep'])
    else:
        if case == 'notes':
            menu('down', 3)
            lines.extend(['press:confirm', 'press:confirm', 'wait-log:Reader action popup bands=',
                          'wait-log:Rendered page in'])
            shot('saved')
            menu('up', 1)
            lines.append('wait-log:Saving 1 bookmarks')
            shot('bookmark')
        if case in ('push', 'device-ahead'):
            lines.extend(['press:down', 'wait-log:Page render'])
        menu('up', 6 if case == 'notes' else 3)
        if case == 'offline':
            lines.extend(['wait-log:Wi-Fi bands='] * 2)
        else:
            lines.append('wait-log:Get progress response')
            if case in ('pull', 'push'):
                shot('choice')
                lines.extend(['press:down', 'wait-quiet:1'])
                shot('other')
                lines.append('press:up')
                lines.append('press:confirm')
            elif case == 'first':
                shot('missing')
                lines.extend(['press:confirm', 'wait-log:Update progress response'])
    shot('end')
    if heap:
        lines.insert(1, 'heap:entry')
        lines.append('heap:end')
    return lines


def card(cli, image, out):
    files = {}
    def visit(folder):
        entries = json.loads(subprocess.check_output([cli, 'sd', 'ls', image, folder]))['entries']
        for entry in entries:
            name = folder + entry['name']
            if entry['isDir']:
                visit(name + '/')
            else:
                dest = out / str(len(files))
                subprocess.run([cli, 'sd', 'get', image, name, dest], check=True, stdout=subprocess.DEVNULL)
                files[name] = capture.sha(dest)
    out.mkdir()
    visit('/')
    return files


def book_card(cli, out, book):
    """Fix the input FAT date before boot. It is part of the reader cache path."""
    image = out / 'input.img'
    subprocess.run([cli, 'sd', 'new', image], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([cli, 'sd', 'put', image, book], check=True, stdout=subprocess.DEVNULL)
    with image.open('r+b') as f:
        def number(at, size):
            f.seek(at)
            return int.from_bytes(f.read(size), 'little')

        boot = number(454, 4) * 512
        if number(boot + 11, 2) != 512 or number(boot + 44, 4) != 2:
            raise ValueError('Unexpected FAT32 geometry')
        root = boot + 512 * (number(boot + 14, 2) + number(boot + 16, 1) * number(boot + 36, 4))
        f.seek(root)
        for offset in range(0, 512, 32):
            entry = f.read(32)
            if entry[:11] == b'ORACLE~1EPU':
                f.seek(root + offset + 22)
                f.write(bytes.fromhex('00002158'))  # 2024-01-01
                return image
    raise ValueError('Missing Oracle.epub on new card')


def run(build, identity, out, case, port, heap=False):
    for key in ('cli', 'qemu'):
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    out.mkdir(parents=True)
    config = out / 'config'
    config.mkdir()
    assets = fixtures.prepare(out, 'reader')
    capture.save(config / 'settings.json', dict(opds_download.CONFIG['settings.json'],
                                                 dictionaryName='Oracle', vocabularyHistoryEnabled=1))
    capture.save(config / 'state.json', {'showBootScreen': True})
    capture.save(config / 'koreader.json', dict(username='oracle', password='fixture', cfgVersion=3,
                 serverUrl=f'http://10.0.2.2:{port}', serverType=2 if case in ('notes', 'sleep') else 1,
                 syncClippings=case == 'notes', syncOnSleep=case in ('sleep', 'binary'), sendMetadata=True,
                 matchMethod=int(case == 'binary'),
                 syncBehavior=int(case in ('server-ahead', 'device-ahead'))))
    if case != 'offline':
        capture.save(config / 'wifi.json', dict(lastConnectedSsid=AP, credentials=[dict(ssid=AP, password='')]))
    if case == 'recover':
        info = out / 'assets/Oracle/Oracle.ifo'
        info.write_text(info.read_text().replace('sametypesequence=m', 'sametypesequence=h'))
        history = out / 'vocabulary.jsonl'
        history.write_bytes(b'{"word":"prior"}\n{"word":')
        assets.append((history, '/'))
    if case == 'notes':
        (config / 'reading_sessions.jsonl').write_text(json.dumps(dict(doc='a'*32, start=1735700000,
                                                                      secs=60, tz=0)) + '\n')
    script = out / 'steps.txt'
    script.write_text('\n'.join(steps(case, heap)) + '\n')
    cli = identity['cli']
    cmd = [cli, 'run', str(build), '--machine', 'x3', '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '60',
           '--ready-timeout', '60', '--out', str(out / 'run'), '--script', str(script),
           '--qemu-arg=-trace', '--qemu-arg=uc8279_refresh', '--qemu-arg=-D', f'--qemu-arg={out / "panel.trace"}']
    if heap:
        cmd.append('--trace')
    if case == 'binary':
        cmd += session_trace_args(build)
    if case in ('notes', 'vocabulary', 'recover'):
        cmd += ['--qemu-arg=-seed', '--qemu-arg=42']
    env = os.environ.copy()
    env.pop('X4NET', None)
    online = case not in ('offline', 'vocabulary', 'recover', 'edit')
    if online:
        cmd += ['--wifi', '--qemu-arg=-global', '--qemu-arg=esp32_wifi.access-points=on']
    book, _ = assets.pop(0)
    cmd += ['--sd', str(book_card(cli, out, book))]
    for path, dest in [(p, '/.crosspoint') for p in sorted(config.iterdir())] + assets:
        cmd.extend(['--put', f'{path}={dest}'])
    calls = []
    with serve(port, case, calls), (out / 'log').open('w') as log, TemporaryDirectory(dir='/tmp') as temp:
        if online:
            # guest-http only accepts bodyless requests and waits for a complete reply.
            target = 'guest-http'
            if case not in ERRORS and case != 'server-ahead':
                relay = Path(temp) / 'relay'
                relay.write_text(f'#!/bin/sh\nexec nc 127.0.0.1 {port}\n')
                relay.chmod(0o700)
                target = f'cmd:{relay}'
            env['X4NET'] = f'-nic user,model=esp32_wifi,restrict=on,guestfwd=tcp:10.0.2.2:{port}-{target}'
        result = subprocess.run(cmd, env=env, stdout=log, stderr=subprocess.STDOUT)
    capture.save(out / 'requests.json', calls)
    result.check_returncode()
    if heap:
        check_heap(out)
    return summarize(cli, out, case, calls)


def check_heap(out):
    reading = network_heap.read(out)
    if not reading.peaks or [row[0] for row in reading.marks] != ['entry', 'end']:
        raise ValueError('Missing heap observations')


def summarize(cli, out, case, calls):
    rows = capture.records(out / 'run/run.jsonl')
    counts = {r['name']: r['panel_refreshes'] for r in rows if r.get('step') == 'mark'}
    shots = {r['name']: [r['pixels_sha256'], counts[r['name']]] for r in rows if r.get('step') == 'shot'}
    modes = [re.sub(r' start_ns=\d+', '', m[0]) for line in (out / 'panel.trace').read_text().splitlines()
             if (m := re.search(r'uc8279_refresh .*', line))]
    files = card(cli, out / 'run/card.img', out / 'card')
    if case == 'edit':
        credentials = out / 'card' / str(list(files).index('/.crosspoint/koreader.json'))
        if json.loads(credentials.read_text())['username'] == 'oracle':
            raise ValueError('Username edit was not saved')
    if case in ('vocabulary', 'recover'):
        history = out / 'card' / str(list(files).index('/vocabulary.jsonl'))
        records = [json.loads(line) for line in history.read_text().splitlines()]
        prior = [{'word': 'prior'}] if case == 'recover' else []
        if records[:-1] != prior or records[-1]['word'] != 'for' or not records[-1]['definition']:
            raise ValueError('Wrong vocabulary history')
    evidence = dict(case=case, shots=shots, modes=modes, files=files, calls=calls)
    capture.save(out / 'result.json', evidence)
    verify(evidence, (out / 'run/log.txt').read_text(errors='replace'))
    return compared(out)


def verify(result, log):
    case = result['case']
    calls = result['calls']
    files = result['files']
    shots = result['shots']
    expected_shots = [step[5:] for step in steps(case) if step.startswith('shot:')]
    if list(shots) != expected_shots:
        raise ValueError('Missing sync screenshot')
    if not result['modes'] or shots['end'][1] != len(result['modes']):
        raise ValueError('Missing panel refresh evidence')
    if 'Starting NTP' in log:
        raise ValueError('Unexpected network clock request')
    if case in ('pull', 'push') and shots['choice'][0] == shots['other'][0]:
        raise ValueError('Selection did not change')
    if case in ('pull', 'server-ahead') and 'Progress saved: spine=1' not in log:
        raise ValueError('Remote chapter was not applied')
    if case in ('sleep', 'binary') and 'Entering deep sleep' not in log:
        raise ValueError('Reader did not reach sleep')
    if case == 'offline' and 'Entering activity: WifiSelection' not in log:
        raise ValueError('Missing offline gate')
    if case in ('vocabulary', 'recover') and '/vocabulary.jsonl' not in files:
        raise ValueError('Missing vocabulary')
    if case == 'binary' and '/.crosspoint/reading_sessions.jsonl' not in files:
        raise ValueError('Missing binary-ID reading session')
    if case in ('sleep', 'notes'):
        for name in ('reading_sessions.jsonl', 'reading_sessions_sync.json'):
            if '/.crosspoint/' + name not in files:
                raise ValueError('Missing ' + name)
    if case == 'notes':
        for folder in ('bookmarks', 'clippings'):
            if not any(k.startswith('/.crosspoint/' + folder + '/') for k in files):
                raise ValueError('Missing ' + folder)

    get = 'GET /syncs/progress/'
    put = 'PUT /syncs/progress'
    bookmarks = 'GET /api/v1/bookmarks/'
    clip = 'GET /api/v1/clippings/'
    sessions = 'PUT /api/v1/stats/sessions'
    expected = {
        'first': [get, put], 'push': [get, put], 'pull': [get],
        'server-ahead': [get, get], 'device-ahead': [get, get, put],
        'offline': [], 'vocabulary': [], 'recover': [], 'edit': [],
        'login': ['GET /users/auth'], 'signup': ['POST /users/create'],
        'sleep': [bookmarks, bookmarks, sessions, get, put],
        'binary': [get, put],
        'notes': [clip, 'PUT /api/v1/clippings/', clip, bookmarks, 'PUT /api/v1/bookmarks/',
                  bookmarks, sessions, get],
    }.get(case, [get])
    actual = [c['method'] + ' ' + c['path'] for c in calls]
    if len(expected) != len(actual) or any(not a.startswith(e) for a, e in zip(actual, expected)):
        raise ValueError(f'Unexpected {case} requests {actual}')
    if any(not c['body'] for c in calls if c['method'] != 'GET'):
        raise ValueError('Missing upload body')
    if case == 'notes' and json.loads(calls[1]['body'])['items'][0]['text'] != 'for':
        raise ValueError('Wrong clipping')
    for status in {
        'login': ['Auth response: 401'], 'signup': ['Create user response: 201'],
        'first': ['Get progress response: 404', 'Update progress response: 200'],
        'push': ['Update progress response: 200'], 'device-ahead': ['Update progress response: 200'],
    }.get(case, []):
        if status not in log:
            raise ValueError('Missing ' + status)
    if case in ERRORS or case == 'timeout':
        code = -1 if case == 'timeout' else ERRORS[case][0]
        if f'Get progress response: {code}' not in log:
            raise ValueError(f'Missing progress status {code}')
    if case in ('bad-json', 'truncated') and 'JSON parse failed' not in log:
        raise ValueError('Bad progress was not rejected')


def checked_time(value, earliest, latest):
    if type(value) is not int or not earliest <= value <= latest:
        raise ValueError(f'Timestamp {value!r} outside [{earliest}, {latest}]')
    return value


def compared(out, *, save=True):
    """Check raw card/upload relationships before writing a separate comparison record."""
    result = json.loads((out / 'result.json').read_text())
    case = result['case']
    files = result['files']
    calls = result['calls']

    def read(path):
        raw = (out / 'card' / str(list(files).index(path))).read_bytes()
        if hashlib.sha256(raw).hexdigest() != files[path]:
            raise ValueError('Card digest mismatch for ' + path)
        return raw

    if case == 'binary':
        path = '/.crosspoint/reading_sessions.jsonl'
        rows = capture.records(out / 'run/run.jsonl')
        renders = [r for r in rows if r.get('text') == 'wait-log:Page render']
        raw = session_bytes(read(path), (out / 'panel.trace').read_text(), renders)
        files[path] = hashlib.sha256(raw).hexdigest()

    if case == 'device-ahead':
        # The base can coalesce a paint after the PUT. Keep both counts and the full
        # trace in the raw evidence, and enforce their observed ranges on each side.
        log = (out / 'run/log.txt').read_text(errors='replace')
        paints = log.count('[FBF] KOReaderSync bands=')
        pixels, refreshes = result['shots']['end']
        if refreshes != len(result['modes']) or refreshes not in (31, 32) or paints not in (4, 5):
            raise ValueError(f'Unexpected device-ahead counts: {refreshes} refreshes, {paints} paints')
        if save:
            capture.save(out / 'counts.json', dict(refreshes=refreshes, paints=paints))
        result = dict(case=case, pixels=pixels, calls=calls, files=files)

    if case in ('vocabulary', 'recover', 'notes', 'sleep'):
        rows = capture.records(out / 'run/run.jsonl')
        end, = [r['guest_ms'] for r in rows if r.get('step') == 'mark' and r['name'] == 'end']
        latest = RTC + end // 1000

    if case in ('vocabulary', 'recover'):
        path = '/vocabulary.jsonl'
        lines = read(path).decode().splitlines(keepends=True)
        entry = json.loads(lines[-1])
        if not re.fullmatch('[0-9a-f]{32}', entry['id']):
            raise ValueError('Invalid vocabulary ID')
        stamp = checked_time(entry['timestamp'], RTC, latest)
        lines[-1] = mask(mask(lines[-1], 'id', entry['id']), 'timestamp', stamp)
        files[path] = hashlib.sha256(''.join(lines).encode()).hexdigest()

    earliest = RTC
    if case == 'notes':
        path = '/.crosspoint/clippings/epub_3902228356.bin'
        raw = bytearray(read(path))
        # This single-entry v4 Oracle.epub file has a 51-byte header and eight u16 fields.
        if raw[:3] != b'\x04\x01\x00' or not re.fullmatch(rb'[0-9a-f]{32}\x00', raw[92:125]):
            raise ValueError('Invalid clipping ID or record')
        body = calls[1]['body']
        item, = json.loads(body)['items']
        earliest = checked_time(item['created_at'], RTC, latest)
        if item['id'] != raw[92:124].decode() or earliest != int.from_bytes(raw[67:71], 'little'):
            raise ValueError('Clipping card and upload disagree')
        raw[92:124] = bytes(32)
        raw[67:71] = bytes(4)
        files[path] = hashlib.sha256(raw).hexdigest()
        calls[1]['body'] = mask(mask(body, 'id', item['id']), 'created_at', earliest)

    if case in ('sleep', 'notes'):
        upload, = [c for c in calls if c['path'] == '/api/v1/stats/sessions']
        path = '/.crosspoint/reading_sessions.jsonl'
        raw = read(path).decode()
        session = json.loads(raw)
        batch = json.loads(upload['body'])
        item, = batch['items']
        start = session['start']
        end = start + session['secs']
        if (item['started_at'], item['ended_at'], item['seconds']) != (start, end, session['secs']):
            raise ValueError('Session card and upload disagree')
        if case == 'sleep':
            earliest = checked_time(end, checked_time(start, RTC, latest), latest)
            # exchange/sessions.rs: id is the decimal start followed by the device MAC.
            ident = item['session_id']
            if not isinstance(ident, str) or not re.fullmatch(f'{start}-[0-9a-f]{{12}}', ident):
                raise ValueError('Session ID does not match start')
            # Keep the checked duration in the upload until both readings are available.
            card = mask(mask(raw, 'start', start), 'secs', session['secs'])
            files[path] = hashlib.sha256(card.encode()).hexdigest()
            body = mask(mask(upload['body'], 'started_at', start), 'ended_at', end)
            prefix = f'"session_id":"{start}-'
            if body.count(prefix) != 1:
                raise ValueError('Expected one canonical session ID')
            upload['body'] = body.replace(prefix, '"session_id":"RTC-')
            print('sync/x3-o0-d0-sleep', path, 'normalized start, secs and upload started_at, ended_at, session_id prefix')
        device = checked_time(batch['device_time'], earliest, latest)
        upload['body'] = mask(upload['body'], 'device_time', device)
        print(f'sync/x3-o0-d0-{case}', upload['path'], 'normalized device_time')

    if save:
        capture.save(out / 'compared.json', result)
    return result


def sleep_duration(record):
    calls = record['calls']
    upload, = [c for c in calls if c['path'] == '/api/v1/stats/sessions']
    item, = json.loads(upload['body'])['items']
    seconds = item['seconds']
    normalized = dict(upload, body=mask(upload['body'], 'seconds', seconds))
    return seconds, dict(record, calls=[normalized if c is upload else c for c in calls])


def compare(reference, result):
    if reference.get('case') == result.get('case') == 'sleep':
        # The 12 s wait, page turn and power hold straddle adjacent guest seconds.
        before, reference = sleep_duration(reference)
        after, result = sleep_duration(result)
        if any(type(s) is not int or s not in (15, 16) for s in (before, after)):
            raise ValueError(f'Expected sleep session of 15–16 s, got parent {before} s, candidate {after} s')
    different = [k for k in sorted(reference.keys() | result.keys()) if reference.get(k) != result.get(k)]
    if different:
        raise ValueError('Sync evidence differs in ' + ', '.join(different))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--emulator-identity', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--case', required=True, choices=CASES)
    parser.add_argument('--port', type=int, required=True)
    parser.add_argument('--heap', action='store_true', help='record allocation trace and heap marks for network_heap.py')
    parser.add_argument('--reference', type=Path, help='directory of a previous run with the same port')
    args = parser.parse_args()
    result = run(args.build.resolve(), json.loads(args.emulator_identity.read_text()), args.out.resolve(),
                 args.case, args.port, args.heap)
    if args.reference:
        # Rejudge old sleep recordings from their card and upload without rewriting them.
        reference = (compared(args.reference, save=False) if args.case == 'sleep' else
                     json.loads((args.reference / 'compared.json').read_text()))
        compare(reference, result)
