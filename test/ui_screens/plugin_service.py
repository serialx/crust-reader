#!/usr/bin/env python3
"""Compare X3 plugin service traffic, card contents and panel output on ui_oracle images."""
import argparse
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
import re
from pathlib import Path
import subprocess
import tempfile
import threading

import guard_pair
from opds_download import loopback_env
from session_clock import RTC, mask, session_bytes, session_trace_args
import plugin_toast as toast
from plugin_toast import capture, fixtures, reference

CASES = {
    'reader': 'Turn an XTC page and deliver the session at sleep.',
    'offline': 'Keep reader events without a saved network.',
    'budget': 'Renew a token and exhaust the four sleep operations.',
    'download': 'Reject a redirect and preserve the previous file.',
    'replace': 'Stream a book to replace an existing file.',
    'cut': 'Preserve a file on an incomplete response.',
    'error': 'Retain a rejected event and continue with another plugin.',
    'timeout': 'Leave the request queued when the guest cannot connect.',
    'catalog': 'Browse a catalog, download a book and save its metadata.',
    'password': 'Mint a catalog token from synthetic configuration and download a book.',
    'login': 'Obtain a device code, poll and browse a bundle catalog.',
    'lists': 'Fetch a list index and follow its server-relative catalog URL.',
    'jobs': 'Fill the web queue, claim a job and report failure.',
}
ROOTS = ('/.crosspoint/plugins', '/plugins', '/.plugins')
OFFLINE_QUEUE = '/.plugins/sample/events.jsonl'
OK = 'press:confirm'
DOWN = 'press:down'


def fixture(out, name, port):
    """A new card for every run. Only the forwarded virtual address has a server."""
    suite = json.loads((toast.HERE / 'screens.json').read_text())
    base = f'http://10.0.2.2:{port}'
    reader = name in ('reader', 'offline')
    fixture_name = {'download': 'entry-hub-done', 'cut': 'entry-hub-error'}.get(name, 'empty')
    assets = fixtures.prepare(out, 'xtc' if reader else fixture_name)

    def put(filename, data, target='/.crosspoint'):
        path = out / filename
        capture.save(path, data)
        assets.append((path, target))

    put('settings.json', dict(suite['settings'], pluginsEnabled=1, clockHasBeenSynced=1, screenInverted=0))
    put('state.json', {'showBootScreen': True})
    if name != 'offline':
        put('wifi.json', dict(lastConnectedSsid=toast.AP, credentials=[dict(ssid=toast.AP, password='')]))

    def plugin(folder, root=0, **manifest):
        path = out / str(root) / folder
        path.mkdir(parents=True)
        assets.append((path, ROOTS[root]))
        capture.save(path / 'manifest.json', dict(title=folder, description='Service fixture'))
        if manifest:
            capture.save(path / 'device.json', dict(title=folder, **manifest))
        return path

    def quarantine(folder):
        # A recursive card copy skips dotfiles. Put the marker explicitly.
        marker = folder / '.installing'
        marker.touch()
        assets.append((marker, ROOTS[0] + '/' + folder.name))

    def post(route, **fields):
        return dict(request=dict(url=base + route, **fields))

    steps = ['ready']
    if name == 'jobs':
        quarantine(plugin('pending'))
        (plugin('sample', 1) / 'plugin.js').write_text('// Public job target\n')
        steps += [DOWN, DOWN, DOWN, OK, OK, 'wait-log:Web server started', 'wait-quiet:2',
                  'shot:server', 'heap:server']
        return assets, steps
    if name in ('login', 'lists'):
        browse = dict(url=base + '/feed', fields=dict(title='title', id='id', version='version'))
        options = {}
        if name == 'login':
            browse['url'] += '?token={token}'
            options = dict(token=dict(file='token.json', path='token'), config=dict(file='config.json'),
                           auth=dict(type='device_code', request=dict(url=base + '/login', body='demo=1'),
                                     poll=dict(url=base + '/poll', body='code={device_code}')))
        else:
            browse.update(lists_url=base + '/index', lists_fields=dict(title='title', url='url'))
        folder = plugin('sample', browse=browse, **options,
                        download=dict(dest_dir='/packages', bundle=dict(base='base', files='files', subdir='{id}')))
        capture.save(folder / 'config.json', {})
        steps += [DOWN, DOWN, OK, 'wait-quiet:2', 'shot:catalog', DOWN, OK,
                  'wait-log:Exiting activity: WifiSelection', 'wait-log:PluginCatalog bands=',
                  'wait-quiet:2', 'shot:start', OK]
        if name == 'login':
            steps += ['wait-quiet:1', 'shot:code', 'wait:12']
        steps += ['wait-quiet:3', 'shot:feed', OK, 'wait-log:Details bands=', 'wait-quiet:2',
                  'shot:details', OK, 'wait-quiet:3', 'shot:installed']
    elif name in ('catalog', 'password'):
        browse = dict(url=base + '/feed', fields=dict(title='title', id='id', description='description'))
        options = {}
        if name == 'password':
            browse['fields']['details_url'] = 'more'
            browse['headers'] = {'Authorization': 'Bearer {token}'}
            options = dict(token=dict(file='token.json', path='token'), config=dict(file='config.json'),
                           auth=dict(type='password', request=dict(url=base + '/mint', method='POST',
                                                                   body='user={cfg.user}'), token_path='access_token'))
        folder = plugin('sample', browse=browse, **options,
                        download=dict(url=base + '/ticket/{id}', method='POST', body='demo=1', url_path='url',
                                      dest_dir='/Books', filename='{title}.txt',
                                      sidecar=dict(path='{dest}.meta.json', body='{"book_id":"{id}"}')),
                        events={'book.downloaded': post('/book', body='{event.path}:{meta.book_id}')})
        if name == 'password':
            capture.save(folder / 'config.json', dict(user='fixture'))
        steps += [DOWN, DOWN, OK, 'wait-quiet:2', 'shot:catalog', DOWN, OK,
                  'wait-log:Exiting activity: WifiSelection', 'wait-log:PluginCatalog bands=',
                  'wait-quiet:3', 'shot:feed', OK, 'wait-log:Details bands=',
                  'wait-quiet:2', 'shot:details', OK, 'wait-quiet:3', 'shot:installed']
    elif reader:
        put('Oracle.xtc.meta.json', dict(ref=42), '/')
        plugin('sample', 2, events={
            'reader.open': dict(post('/open', body='{event.book}:{meta.ref}'), require_meta='ref'),
            'reader.session': dict(post('/session', body='{event.book}:{event.end_progress_bp}'), connect=True),
            'reader.exit': post('/exit', body='{event.percent}'),
            'sleep.enter': post('/sleep', body='{event.book}:{event.end_percent}')})
        steps += [OK, OK, 'wait-log:Rendered page', 'shot:first', 'wait:11',
                  'press:right', 'wait-log:Rendered page', 'wait-quiet:2', 'shot:next']
    elif name == 'budget':
        p = plugin('sample', token=dict(file='token.json', path='token'), config=dict(file='config.json'),
                   auth=dict(type='password', request=dict(url=base + '/mint', method='POST', body='user={cfg.user}'),
                             token_path='access_token'),
                   events={'book.downloaded': post('/push/{event.n}', headers={'Authorization': 'Bearer {token}'},
                                                   body='{event.id}'), 'sleep.enter': post('/sleep')})
        capture.save(p / 'token.json', dict(token='old'))
        capture.save(p / 'config.json', dict(user='fixture'))
        (p / 'events.jsonl').write_text(''.join(json.dumps(dict(e='book.downloaded', ts=1, id=f'id{i}',
                                                               vars=dict(n=str(i)))) + '\n' for i in range(3)))
    elif name in ('download', 'cut', 'replace'):
        (out / 'daily.txt').write_bytes(b'old')
        assets.append((out / 'daily.txt', '/'))
        plugin('sample', 1, events={'sleep.enter': dict(download=dict(url=base + '/' + name, dest='/daily.txt'))})
    elif name == 'error':
        (plugin('broken') / 'device.json').write_text('{"events":')
        quarantine(plugin('pending', events={'sleep.enter': post('/blocked')}))
        plugin('sample', events={'sleep.enter': post('/error')})
        plugin('sample', 1, events={'sleep.enter': post('/shadow')})
        plugin('last', 2, events={'sleep.enter': post('/last')})
    elif name == 'timeout':
        # No guestfwd for this virtual address. Slirp is restricted.
        plugin('sample', events={'sleep.enter': dict(request=dict(url=f'http://10.0.2.9:{port}/silent'))})
    steps += ['wait-quiet:2', 'shot:before', 'press:power:1600', 'wait-log:Entering deep sleep',
              'wait-quiet:2', 'shot:end', 'heap:end']
    return assets, steps


class Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def do_GET(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0))).decode()
        self.server.calls.append(dict(method=self.command, path=self.path, headers=list(self.headers.raw_items()), body=body))
        data = {'/feed': b'[{"title":"Sample","id":"7","description":"Test text"}]', '/ticket/7': b'{"url":"/file"}',
                '/file': b'Public book text.', '/replace': b'New book.', '/mint': b'{"access_token":"new"}', '/cut': b'part'}.get(self.path, b'')
        base = f'http://10.0.2.2:{self.server.server_port}'
        if self.path == '/feed' and self.headers.get('Authorization') == 'Bearer new':
            data = b'[{"title":"Sample","id":"7","more":"/details"}]'
        elif self.path == '/details':
            data = b'A public description fetched for the selected book.'
        elif self.path in ('/feed?token=demo', '/bundles'):
            data = json.dumps([dict(title='Package', id='demo', version='1', base=base + '/bundle/',
                                    files=['manifest.json', 'plugin.js'])]).encode()
        elif self.path == '/login':
            data = json.dumps(dict(user_code='USER', device_code='demo', verification_uri=base + '/link')).encode()
        else:
            data = {'/poll': b'{"access_token":"demo"}', '/index': b'{"lists":[{"title":"Packages","url":"/bundles"},{"title":"Other","url":"/other"}]}',
                    '/bundle/manifest.json': b'{"title":"Demo"}', '/bundle/plugin.js': b'// Demo'}.get(self.path, data)
        code = {'/error': 503, '/download': 302, '/feed?token=': 401}.get(self.path, 200)
        if self.headers.get('Authorization') == 'Bearer old':
            code = 401
        self.send_response_only(code)
        if code == 302:
            self.send_header('Location', f'http://10.0.2.2:{self.server.server_port}/file')
        self.send_header('Content-Length', str(len(data) + 10 * (self.path == '/cut')))
        self.send_header('Connection', 'close')
        self.end_headers()
        self.wfile.write(data)

    do_POST = do_PUT = do_PATCH = do_DELETE = do_GET

    def log_message(self, *args):
        pass


def jobs(port, calls):
    def request(path, payload=None, status=200):
        method = 'GET' if payload is None else 'POST'
        body = '' if payload is None else json.dumps(payload)
        headers = {'Host': '10.0.2.15', 'Connection': 'close', 'Content-Type': 'application/json',
                   'Content-Length': str(len(body)), 'Accept-Encoding': 'identity'}
        if isinstance(payload, str):
            body = payload
            headers.update({'Content-Length': str(len(body)), 'Content-Type': 'multipart/form-data; boundary=demo'})
        client = http.client.HTTPConnection('127.0.0.1', port, timeout=10)
        try:
            client.request(method, path, body, headers)
            response = client.getresponse()
            data = response.read()
            calls.append(dict(method=method, path=path, headers=headers, body=body, status=response.status,
                              response=hashlib.sha256(data).hexdigest()))
            if response.status != status:
                raise ValueError(f'{path}: {response.status} instead of {status}')
            if path == '/api/plugins' and [p['name'] for p in json.loads(data)] != ['sample']:
                raise ValueError('Expected only the installed browser plugin')
            if path.startswith('/api/plugin-jobs'):
                return json.loads(data)
        finally:
            client.close()

    request('/plugins-run')
    request('/api/plugins')
    request('/plugin?name=sample&file=plugin.js')
    request('/api/crypto', dict(op='sha256', data='YWJj'))
    url = f'http://10.0.2.2:{port + 100}/file'
    request('/api/relay', dict(plugin='sample', method='GET', url=url, headers={}, body=''))
    for method in ('GET', 'POST', 'PUT', 'PATCH', 'DELETE'):
        request('/api/fetch', dict(plugin='sample', url=url.replace('/file', '/download') if method == 'GET' else url,
                                   dest=f'/{method}.txt', method=method,
                                   headers={}, body='' if method == 'GET' else 'test'))
    request('/api/plugin-fs?plugin=sample&path=/note.txt',
            '--demo\r\nContent-Disposition: form-data; name="file"; filename="data"\r\n'
            'Content-Type: application/octet-stream\r\n\r\nnote\r\n--demo--\r\n')
    route = '/api/plugin-jobs'
    job = dict(plugin='sample', action='sync', args=dict(page=2))
    ids = [request(route, job)['id'] for _ in range(6)]
    if request(route, job, 503) != {'error': 'job queue full'}:
        raise ValueError('Expected a full queue')
    claim = request(route + '/claim?plugin=sample')
    if claim['id'] != ids[0] or claim['args'] != job['args']:
        raise ValueError(claim)
    result = dict(id=ids[0], ok=False, result={'error': 'fixture'})
    request(route + '/complete', dict(result, claim=0), 409)
    request(route + '/complete', dict(result, claim=claim['claim']))
    if request(route + '/status?id=' + str(ids[0]))['state'] != 'error':
        raise ValueError('Missing plugin failure')


# These files use the boot nonce (PluginEvents.cpp) and the X3 RTC. Keep
# the raw card hashes for diagnosis. Check generated fields before comparing
# the rest of each line, including whitespace, event order and id counter.
def queue_bytes(raw):
    nonce = None
    previous = RTC
    normalized = []
    for line in raw.splitlines(keepends=True):
        event = json.loads(line)
        if event['id'] == 'id2':  # The untouched line in the budget fixture.
            normalized.append(line)
            continue
        match = re.fullmatch(rb'([0-9a-f]{8})-[1-9][0-9]*', event['id'].encode())
        if not match or nonce is not None and match[1] != nonce:
            raise ValueError('Invalid event nonce')
        nonce = match[1]
        if type(event['ts']) is not int or not previous <= event['ts'] <= RTC + 120:
            raise ValueError('Invalid event time')
        previous = event['ts']
        line = line.replace(b'"id":"' + nonce + b'-', b'"id":"nonce-', 1)
        normalized.append(line.replace(b'"ts":' + str(previous).encode(), b'"ts":RTC', 1))
    return b''.join(normalized)


def offline_queue_bytes(raw, session):
    """Check the queued copy against the session already verified at both renders."""
    lines = raw.splitlines(keepends=True)
    events = [json.loads(line) for line in lines]
    indexes = [i for i, event in enumerate(events) if event['e'] == 'reader.session']
    if len(indexes) != 1:
        raise ValueError('Expected one queued reader session')
    index = indexes[0]
    queued = events[index]['vars']
    start, seconds = session['start'], session['secs']
    expected = dict(start_time=start, duration_seconds=seconds, end_time=start + seconds)
    for field, value in expected.items():
        if queued.get(field) != str(value):
            raise ValueError(f'Queued {field} differs from reader session')
    text = lines[index].decode()
    for field, value in expected.items():
        text = mask(text, field, str(value))
    lines[index] = text.encode()
    return queue_bytes(b''.join(lines))


def card(cli, image, out=None, renders=None, *, offline=False):
    files = {}
    queue = None
    session = None
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'data'
        pending = ['/']
        while pending:
            folder = pending.pop()
            listing = json.loads(subprocess.check_output([cli, 'sd', 'ls', image, folder]))
            for entry in listing['entries']:
                name = folder + entry['name']
                if entry['isDir']:
                    pending.append(name + '/')
                    files[name + '/'] = None
                else:
                    subprocess.run([cli, 'sd', 'get', image, name, path], check=True, stdout=subprocess.DEVNULL)
                    files[name] = capture.sha(path)
                    if out and name.endswith('/events.jsonl'):
                        capture.save(out / 'raw-events.json', {'path': name, 'sha256': files[name],
                                                              'lines': path.read_text().splitlines()})
                        if offline and name == OFFLINE_QUEUE:
                            queue = path.read_bytes()
                        else:
                            files[name] = hashlib.sha256(queue_bytes(path.read_bytes())).hexdigest()
                    if renders is not None and name == '/.crosspoint/reading_sessions.jsonl':
                        raw = path.read_bytes()
                        (out / 'raw-session.jsonl').write_bytes(raw)
                        checked = session_bytes(raw, (out / 'panel.trace').read_text(), renders)
                        files[name] = hashlib.sha256(checked).hexdigest()
                        session = json.loads(raw)
                    path.unlink()
    if renders is not None and session is None:
        raise ValueError('Missing reader session')
    # Directory traversal can visit the outbox before the session file.
    if offline:
        if queue is None or session is None:
            raise ValueError('Missing offline queue or checked session')
        checked = offline_queue_bytes(queue, session)
        files[OFFLINE_QUEUE] = hashlib.sha256(checked).hexdigest()
    return files


def run(identity, build, out, port, name):
    out.mkdir(parents=True)
    assets, steps = fixture(out, name, port)
    script = out / 'steps'
    script.write_text('\n'.join(steps) + '\n')
    cli = identity['cli']
    cmd = [cli, 'run', str(build), '--machine', 'x3', '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--ready-timeout', '60', '--out', str(out / 'run'), '--script', str(script),
           '--qemu-arg=-global', '--qemu-arg=esp32_wifi.access-points=on',
           '--qemu-arg=-trace', '--qemu-arg=uc8279_refresh', '--qemu-arg=-D', f'--qemu-arg={out / "panel.trace"}',
           '--qemu-arg=-plugin', f"--qemu-arg={identity['wire_plugin']},out={out / 'wire'}"]
    for path, target in assets:
        cmd += ['--put', f'{path}={target}']
    reader = name in ('reader', 'offline')
    if reader:
        cmd += session_trace_args(build)
    calls = []
    server_port = port + 100 if name == 'jobs' else port
    with HTTPServer(('127.0.0.1', server_port), Handler) as server, (out / 'run.log').open('w') as log, \
            (out / 'stderr.log').open('w') as err:
        server.calls = calls
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            if name == 'jobs':
                guard_pair.run_web(cmd, build, out, log, err, None, port, operation=lambda p: jobs(p, calls),
                                   relay_port=server_port)
            elif name == 'reader':
                # Keep the POST body streaming, but block external SNTP replies.
                with tempfile.TemporaryDirectory(prefix='reader-') as work:
                    subprocess.run(cmd + ['--wifi'], stdout=log, stderr=err,
                                   env=loopback_env(port, work, stream=True), timeout=240, check=True)
            else:
                # guest-http stops the CPU at the end of the headers. A separate
                # body write needs ordinary NAT to the host loopback alias instead.
                net = '-nic user,model=esp32_wifi'
                if name not in ('catalog', 'budget', 'login', 'password'):
                    net += f',restrict=on,guestfwd=tcp:10.0.2.2:{port}-guest-http'
                subprocess.run(cmd + ['--wifi'], stdout=log, stderr=err, env=dict(os.environ, X4NET=net),
                               timeout=240, check=True)
        finally:
            server.shutdown()
            capture.save(out / 'calls.json', calls)
    rows = capture.records(out / 'run/run.jsonl')
    trace = toast.events(capture.records(out / 'run/console.jsonl'))
    frames, _, triggers = reference.wire(out / 'wire', 0x12)
    result = dict(calls=calls, shots=[(r['name'], r['pixels_sha256']) for r in rows if r.get('step') == 'shot'],
                  refreshes=[text for _, kind, text in trace if kind == 'refresh'],
                  triggers=triggers, transactions=len(frames),
                  wire=hashlib.sha256('\n'.join(frames).encode()).hexdigest(),
                  controller=[line[line.index('uc8279_refresh '):] for line in (out / 'panel.trace').read_text().splitlines()
                              if 'uc8279_refresh ' in line])
    renders = [r for r in rows if r.get('text') == 'wait-log:Rendered page'] if reader else None
    result['files'] = card(cli, out / 'run/card.img', out, renders, offline=name == 'offline')
    result['queued'] = queued(out)
    capture.save(out / 'result.json', result)
    return result


def queued(out):
    path = out / 'raw-events.json'
    if not path.exists():
        return []
    return [json.loads(line)['e'] for line in json.loads(path.read_text())['lines']]


def validate(name, result):
    # A matching pair of empty drains or error screens must also fail.
    calls = [c for c in result['calls'] if 'status' not in c]
    routes = [c['path'] for c in calls]
    expected = {
        'reader': ['/open', '/session', '/sleep'], 'offline': [], 'timeout': [],
        'error': ['/error', '/last'], 'budget': ['/push/0', '/mint', '/push/0', '/push/1'],
        'catalog': ['/feed', '/ticket/7', '/file', '/book'],
        'password': ['/mint', '/feed', '/details', '/ticket/7', '/file', '/book'],
        'jobs': ['/file', '/download'] + ['/file'] * 5,
        'lists': ['/index', '/bundles', '/bundle/manifest.json', '/bundle/plugin.js'],
        'login': ['/login', '/poll', '/feed?token=demo', '/bundle/manifest.json', '/bundle/plugin.js'],
    }
    if routes != expected.get(name, ['/' + name]):
        raise ValueError(f'{name}: unexpected requests {routes}')
    pending = {
        'offline': ['reader.open', 'reader.session', 'sleep.enter', 'reader.exit'],
        'reader': ['reader.exit'],
        'budget': ['book.downloaded', 'sleep.enter'],
    }
    if name in ('error', 'cut', 'timeout', 'download'):
        pending[name] = ['sleep.enter']
    if result['queued'] != pending.get(name, []):
        raise ValueError(f"{name}: unexpected outbox {result['queued']}")
    if not all(result[k] for k in ('shots', 'refreshes', 'transactions', 'triggers', 'controller')):
        raise ValueError(f'{name}: missing display observations')
    if name == 'budget':
        auth = [dict(c['headers']).get('Authorization') for c in calls]
        if auth != ['Bearer old', None, 'Bearer new', 'Bearer new']:
            raise ValueError(f'Bad token exchange: {auth}')
    if name == 'reader' and [c['body'] for c in calls] != ['/Oracle.xtc:42', '/Oracle.xtc:6600', '/Oracle.xtc:66']:
        raise ValueError('Missing sidecar or reading progress')
    if name in ('catalog', 'password') and calls[-1]['body'] != '/Books/Sample.txt:7':
        raise ValueError('Missing download metadata')
    expected_files = {}
    if name in ('download', 'cut', 'replace'):
        expected_files['/daily.txt'] = b'New book.' if name == 'replace' else b'old'
    if name in ('login', 'lists'):
        expected_files['/packages/demo/manifest.json'] = b'{"title":"Demo"}'
        expected_files['/packages/demo/plugin.js'] = b'// Demo'
    if name == 'jobs':
        methods = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE']
        if [c['method'] for c in calls[2:]] != methods:
            raise ValueError('Missing fetch method')
        expected_files.update({f'/{m}.txt': b'Public book text.' for m in methods})
        expected_files['/note.txt'] = b'note'
    if name in ('catalog', 'password'):
        expected_files['/Books/Sample.txt'] = b'Public book text.'
    for path, data in expected_files.items():
        if result['files'].get(path) != hashlib.sha256(data).hexdigest():
            raise ValueError(f'{name}: incorrect {path}')


def compare(name, baseline, result):
    if result != baseline:
        changed = [key for key in baseline.keys() | result.keys() if baseline.get(key) != result.get(key)]
        raise ValueError(f'{name} differs: {sorted(changed)}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('builds', type=Path, nargs='+')
    parser.add_argument('--emulator-identity', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--slot', type=int, required=True)
    parser.add_argument('--cases', nargs='+', choices=CASES, default=list(CASES))
    args = parser.parse_args()
    identity = json.loads(args.emulator_identity.read_text())
    for key in ['cli', 'qemu', 'wire_plugin']:
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    for name in args.cases:
        results = []
        for i, build in enumerate(args.builds):
            result = run(identity, build.resolve(), args.out.resolve() / name / str(i), 19300 + args.slot, name)
            validate(name, result)
            results.append(result)
        for result in results[1:]:
            compare(name, results[0], result)
        print(name, 'OK')


if __name__ == '__main__':
    main()
