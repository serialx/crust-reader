"""X3 pair fixtures for Updates, web fonts, queued events, reading and Home."""
import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import re
import subprocess
import threading

import capture
import fault
import fixtures
import opds_download
import settings_pairs as settings
import stored_card

FONT = 'exercise/x3-font-download-refused'
OTA = 'exercise/x3-ota-no-asset'
WEB = 'exercise/x3-transfer-font-delete'
ROTATE = 'exercise/x3-outbox-rotate'
SHORT = 'exercise/x3-outbox-short'
CANCEL = 'exercise/x3-firmware-cancel'
REPLAY = 'exercise/x3-firmware-replay'
XTC = 'exercise/x3-xtc-gray-full'
PNG = 'exercise/x3-epub-png-cover'
EPUB_KEPT = 'exercise/x3-epub-progress-kept'
XTC_KEPT = 'exercise/x3-xtc-progress-kept'
PROGRESS = {
    EPUB_KEPT: ('reader', 'epub_3902228356', 'Page render'),
    XTC_KEPT: ('xtc', 'xtc_4256044182', 'Rendered page 1/3'),
}
# One independent Power+Down capture per stop. Earlier feedback cannot repair
# or replace the source that the navigation itself left on the panel.
PICTURES = {
    'exercise/x3-picture-home': 'Home',
    'exercise/x3-picture-root': 'SettingsList',
    'exercise/x3-picture-display': 'Settings',
    'exercise/x3-picture-value': 'Settings',
    'exercise/x3-picture-moved': 'Settings',
    'exercise/x3-picture-dismiss': 'Settings',
    'exercise/x3-picture-back-root': 'SettingsList',
    'exercise/x3-picture-back-home': 'Home',
    'exercise/x3-picture-language': 'LanguageSelect',
    'exercise/x3-picture-back-general': 'Settings',
}
ACTIVITIES = {
    **{case: [activity for _, activity, _ in stops] for case, stops in settings.STOPS.items()},
    **{name: [activity, activity] for name, activity in PICTURES.items()},
    FONT: ['FontDownload', 'FontDownload'],
    OTA: ['OtaUpdate'],
    WEB: ['CrossPointWebServer', 'CrossPointWebServer', 'Home'],
    ROTATE: ['XtcReader'],
    SHORT: ['XtcReader'],
    CANCEL: ['Confirmation', 'Settings'],
    REPLAY: ['SdFirmwareUpdate', 'SdFirmwareUpdate'],
    XTC: ['XtcReader', 'XtcReader'],
    PNG: ['Home'],
    EPUB_KEPT: ['EpubReader'],
    XTC_KEPT: ['XtcReader'],
}
CASES = tuple(ACTIVITIES)
PREVIOUS = b'{"e":"previous"}\n'
OK = 'press:confirm'
DOWN = 'press:down'
FONT_ENDPOINT = (rb'https://github\.com/crosspoint-reader/crosspoint-fonts/releases/download/[^/\0]+/fonts\.json\0',
                 '/fonts.json')
ENDPOINTS = {
    FONT: FONT_ENDPOINT,
    settings.UPDATE: FONT_ENDPOINT,
    OTA: (rb'https://api\.github\.com/repos/serialx/crust-reader/releases/latest\0', '/latest'),
}


def png_book(root):
    # The standard EPUB fixture declares a JPEG. Match the manifest to the PNG.
    def rename(files):
        files['test.png'] = files.pop('test.jpg')
        files['book.opf'] = files['book.opf'].replace(b'test.jpg', b'test.png').replace(b'image/jpeg', b'image/png')

    book = root / 'Oracle.epub'
    cover = root / 'cover.png'
    fixtures.cover_png(cover)
    fixtures.epub(book, cover=cover.read_bytes())
    fixtures.edit_epub(book, rename)
    return book


def picture(case, root):
    from presentation_faults import CHORD
    suite = json.loads((capture.HERE / 'screens.json').read_text())
    groups = {group['id']: group['screens'] for group in suite['groups']}
    general, display = groups['general'], groups['display']
    back = 'press:back'
    # Reuse the stock actions up through the value popup or Language picker.
    section, popup, move = (screen['steps'] for screen in display[:3])
    moved = section + popup + move
    language = [step for screen in general[:4] for step in screen['steps']]
    routes = {
        'home': general[0]['steps'], 'root': general[1]['steps'],
        'display': section, 'value': section + popup, 'moved': moved,
        'dismiss': moved + [back], 'back-root': moved + [back] * 2, 'back-home': moved + [back] * 3,
        'language': language, 'back-general': language + [back],
    }
    stop = case.removeprefix('exercise/x3-picture-')
    capture.save(root / 'settings.json', dict(suite['settings'], uiTheme=0, orientation=0, screenInverted=0))
    capture.save(root / 'state.json', dict(showBootScreen=True))
    assets = [(root / file, '/.crosspoint') for file in ('settings.json', 'state.json')]
    return assets, ['ready', *routes[stop], 'wait-quiet:2', 'shot:before', 'heap:before', 'wait:3',
                    *CHORD, 'wait:6', 'wait-quiet:2', 'shot:restored', 'heap:restored']


def prepare(case, root, port):
    if case in PROGRESS:
        fixture, folder, ready = PROGRESS[case]
        assets = fixtures.prepare(root, fixture)
        cache = root / folder
        cache.mkdir()
        (cache / 'progress.bin').write_bytes(b'x')
        capture.save(root / 'settings.json', dict(uiTheme=0))
        capture.save(root / 'state.json', dict(showBootScreen=True))
        assets.extend((root / name, '/.crosspoint') for name in (folder, 'settings.json', 'state.json'))
        return assets, ['ready', OK, OK, 'wait-log:' + ready, 'wait-quiet:2', 'shot:first', 'heap:first']
    if case in settings.SLEEP:
        return settings.sleep_card(case, root)
    if case in PICTURES:
        return picture(case, root)
    if case in (XTC, PNG):
        if case == XTC:
            assets = fixtures.prepare(root, 'xtc-gray-full')
            steps = ['ready', OK, OK, 'wait-log:Rendered page 1/3', 'wait-quiet:2', 'shot:first', 'heap:first',
                     'press:right', 'wait-log:Rendered page 2/3', 'wait-quiet:2', 'shot:next', 'heap:next']
        else:
            assets = [(png_book(root), '/')]
            recent = dict(path='/Oracle.epub', title='Oracle', author='Public Test',
                          coverBmpPath='/.crosspoint/missing_epub/thumb_[HEIGHT].bmp')
            capture.save(root / 'recent.json', dict(books=[recent]))
            assets.append((root / 'recent.json', '/.crosspoint'))
            # Home converts the cover during boot. Check the full log in check().
            steps = ['ready', 'wait-quiet:2', 'shot:cover', 'heap:cover']
        capture.save(root / 'settings.json', dict(uiTheme=2 if case == PNG else 0))
        capture.save(root / 'state.json', dict(showBootScreen=True))
        assets.extend((root / name, '/.crosspoint') for name in ('settings.json', 'state.json'))
        return assets, steps
    if case in (ROTATE, SHORT):
        import plugin_service
        assets, _ = plugin_service.fixture(root, 'offline', port)
        (root / '2/sample/events.jsonl').write_bytes(b' ' * 4097 if case == ROTATE else PREVIOUS)
        return assets, ['ready', OK, OK, 'wait-log:Rendered page', 'wait-quiet:2', 'shot:first', 'heap:first']
    fixture = {WEB: 'empty+sd-font', settings.DICTIONARY: 'reader', settings.POST: 'reader'}
    kind = 'empty+sd-ui-font' if case in settings.UI_FONT else fixture.get(case, 'empty')
    assets = fixtures.prepare(root, kind)
    if case == settings.POST:
        # Keep the dictionary but leave Home on the no-book route to File Transfer.
        assets = [(path, target) for path, target in assets if target == '/.dictionaries']
    wifi = dict(lastConnectedSsid='PICSimLabWifi', credentials=[
        dict(ssid='PICSimLabWifi', password_len=0, password_crc32=0)])
    config = dict(opds_download.CONFIG)
    if case == WEB:
        config['settings.json'] = dict(config['settings.json'], sdFontFamilyName='NotoSans', fontPointSize=14)
    if case in settings.UI_FONT:
        config['settings.json'] = dict(config['settings.json'], uiFontFamilyName=settings.FAMILY)
    if case not in (CANCEL, REPLAY, settings.SPACING, settings.DICTIONARY):
        config['wifi.json'] = wifi
    for path, data in config.items():
        capture.save(root / path, data)
        assets.append((root / path, '/.crosspoint'))
    if case in settings.STOPS:
        return assets, settings.steps(case)
    if case in (CANCEL, REPLAY):
        steps = ['ready', 'press:up', OK, OK, 'press:up', 'press:up', OK, OK, 'wait-quiet:2']
        if case == REPLAY:
            from presentation_faults import CHORD
            (root / 'Invalid.bin').write_bytes(b'not firmware')
            assets.append((root / 'Invalid.bin', '/'))
            return assets, steps + ['shot:error', 'heap:error', *CHORD, 'wait:6', 'wait-quiet:2',
                                    'shot:replay', 'heap:replay']
        # SD preflight only. As in test/web_jobs/oracle.cpp, one segment, here all zeros.
        sample = bytearray(65536)
        sample[0:2] = bytes((0xe9, 1))
        sample[12] = 5
        sample[28:32] = (65500).to_bytes(4, 'little')
        sample[-1] = 0xef
        (root / 'Sample.bin').write_bytes(sample)
        assets.append((root / 'Sample.bin', '/'))
        return assets, steps + ['shot:prompt', 'heap:prompt', 'press:back', 'wait-quiet:2', 'shot:cancel', 'heap:cancel']
    if case == WEB:
        return assets, ['ready', DOWN, DOWN, OK, OK, 'wait-log:Web server started', 'wait-quiet:2',
                        'shot:server', 'heap:server']
    steps = ['ready', 'press:up', OK]
    if case == FONT:
        # Let the network settle before the second request.
        steps += [DOWN, DOWN, OK, DOWN, OK, 'wait-log:Downloaded .* bytes', 'wait-log:FontDownload bands=',
                  'wait:6', 'wait-quiet:2', 'shot:fonts', 'heap:fonts', OK, 'wait-log:Downloaded .* bytes',
                  'wait-log:FontDownload bands=']
    else:
        steps += [OK, 'press:up', 'press:up', 'press:up', OK, 'wait-log:asset in latest release']
    return assets, steps + ['wait-quiet:2', 'shot:refused', 'heap:refused']


def endpoint(build, case, port):
    """Redirect only the exact compiled URL in the running guest. Never rewrite a build file."""
    from elftools.elf.elffile import ELFFile
    pattern, path = ENDPOINTS[case]
    with (build / 'firmware.elf').open('rb') as stream:
        matches = [(segment['p_vaddr'] + m.start(), m.group())
                   for segment in ELFFile(stream).iter_segments() if segment['p_type'] == 'PT_LOAD'
                   for m in re.finditer(pattern, segment.data())]
    replacement = f'http://10.0.2.2:{port}{path}'.encode() + b'\0'
    if len(matches) != 1 or len(replacement) > len(matches[0][1]):
        raise ValueError(f'Expected one replaceable {path} URL in {build}')
    return (*matches[0], replacement)


def replies(case, port):
    if case == OTA:
        return {'/latest': b'{"tag_name":"9.9.9","assets":[]}'}
    body = b'Public invalid font'
    family = dict(name='Aster', description='Test family', scripts=[],
                  files=[dict(name='Aster.cpfont', size=len(body), crc32=0)])
    manifest = dict(version=1, baseUrl=f'http://10.0.2.2:{port}/', scriptGroups=[], families=[family])
    return {'/fonts.json': json.dumps(manifest).encode(), '/Aster.cpfont': body}


def delete_font(port):
    conn = http.client.HTTPConnection('127.0.0.1', port, timeout=10)
    try:
        conn.request('POST', '/api/fonts/delete', '{"family":"NotoSans"}', {'Content-Type': 'application/json'})
        response = conn.getresponse()
        body = response.read()
        if response.status != 200:
            raise ValueError((response.status, body))
    finally:
        conn.close()


def run(args, cmd, build, root, out, err, run_web):
    case, port = args.case, args.port
    if case in settings.STOPS and case != settings.UPDATE:
        return settings.run(case, cmd, root, out, err, port)
    if case in PICTURES:
        if fault.run_with_breakpoint(cmd, build, root, out, err, args.gdb, 'displayed-source',
                                     after=(out.name, 'heap:before', 1)):
            raise RuntimeError(f'Screenshot capture failed in {root}')
        return
    if case in PROGRESS:
        # Stabilize the FAT date in the EPUB cache key before the first boot.
        i = cmd.index('--put')
        assets = [arg.rsplit('=', 1) for arg in cmd[i+1::2]]
        image = root / 'input.img'
        capture.save(root / 'before.json', stored_card.seed(cmd[0], image, assets))
        subprocess.run(cmd[:i] + ['--sd', image], stdout=out, stderr=err, check=True)
        return
    if case in (ROTATE, CANCEL, REPLAY, XTC, PNG):
        subprocess.run(cmd, stdout=out, stderr=err, check=True)
        return
    if case == SHORT:
        if fault.run_with_breakpoint(cmd, build, root, out, err, args.gdb, None, denied=['xp_outbox_write']):
            raise RuntimeError(f'Outbox capture failed in {root}')
        return
    cmd += ['--qemu-arg=-global', '--qemu-arg=esp32_wifi.access-points=on']
    if case == WEB:
        run_web(cmd, build, root, out, err, args.gdb, port, operation=delete_font)
        return
    routes = settings.update_files(root, port) if case == settings.UPDATE else replies(case, port)
    calls = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            calls.append(self.path)
            if self.path not in routes:
                return self.send_error(404)
            body = routes[self.path]
            self.send_response_only(200)
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Connection', 'close')
            self.end_headers()
            self.wfile.write(body)

    with HTTPServer(('127.0.0.1', port), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            cmd += ['--wifi']
            code = fault.run_with_breakpoint(cmd, build, root, out, err, args.gdb, 'loopback',
                                             endpoint=endpoint(build, case, port),
                                             env=opds_download.loopback_env(port, root, stream=case == settings.UPDATE))
        finally:
            server.shutdown()
            thread.join()
    capture.save(root / 'calls.json', calls)
    if code or calls != list(routes):
        raise ValueError(f'Unexpected update capture in {root}: exit {code}, calls {calls}')


def check_picture(root, case, cli, shots, logs):
    readings = re.findall(r'^displayed-source=([01])$', (root / 'gdb.log').read_text(), re.M)
    if len(readings) != 1:
        raise ValueError(f'Missing or ambiguous displayed source observation in {root}')
    present = readings == ['1']
    capture.save(root / 'source.json', {'displayed_source': present})
    if not present:
        raise ValueError(f'{case} has no displayed source before the screenshot')
    digest = capture.check_picture(root, cli, [row['line'] for row in logs], root / 'run/shots/before.png', case)
    if shots[0][1] != shots[1][1]:
        raise ValueError(f'{case} lost the displayed picture after screenshot feedback')
    return dict(displayed_source=present, screenshot_sha256=digest)


def check(case, root, cli, shots, logs):
    if [shot[2] for shot in shots] != ACTIVITIES[case]:
        raise ValueError(f'Wrong activity sequence in {root}: {shots}')
    if case in settings.STOPS:
        return settings.check(case, root, shots, logs)
    if case in PROGRESS:
        folder = PROGRESS[case][1]
        files = stored_card.record(root)
        paths = [path for path in files
                 if path.startswith('/.crosspoint/' + folder) and path.endswith('/progress.bin')]
        if len(paths) != 1:
            raise ValueError(f'Expected one saved page, got {paths}')
        saved = root / 'saved-progress.bin'
        subprocess.run([cli, 'sd', 'get', root / 'run/card.img', paths[0], saved], check=True)
        if saved.read_bytes() != b'x':
            raise ValueError(f'{case} replaced the unread page with {saved.read_bytes().hex()}')
        return dict(files=files)
    if case == XTC and shots[0][1] == shots[1][1]:
        raise ValueError('Expected two different grayscale pages')
    if case == PNG and not any('Generated thumb BMP from PNG cover image, success: yes' in e['line'] for e in logs):
        raise ValueError('Missing PNG cover conversion')
    if case == REPLAY:
        if shots[0][1] != shots[1][1] or not any('Screenshot saved' in line['line'] for line in logs):
            raise ValueError('Expected a saved screenshot and restoration of the error screen')
    if case in (WEB, FONT):
        listing = subprocess.check_output([cli, 'sd', 'ls', root / 'run/card.img', '/.fonts'])
        if json.loads(listing)['entries']:
            raise ValueError('A font remains on the card after deletion or refusal')
        if case == WEB and not any('Deleted font family: NotoSans' in line['line'] for line in logs):
            raise ValueError('Missing deletion of the active font')
    if case in (ROTATE, SHORT):
        import plugin_service
        target = root / 'events.jsonl'
        subprocess.run([cli, 'sd', 'get', root / 'run/card.img', plugin_service.OFFLINE_QUEUE, target], check=True)
        queue = target.read_bytes()
        if case == SHORT:
            if queue != PREVIOUS:
                raise ValueError('Short write changed the previous event')
        else:
            event = json.loads(queue)
            if (not queue.startswith(b'{') or event['e'] != 'reader.open'
                    or event['vars'] != {'book': '/Oracle.xtc'}):
                raise ValueError('Expected one new event after rotation')
            plugin_service.queue_bytes(queue)  # Validate the generated nonce and guest timestamp.
