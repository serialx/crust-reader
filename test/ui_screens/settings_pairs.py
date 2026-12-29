"""Settings edits, Library sleep and active SD menu fonts on X3 and X4. Each stop has a picture and a fresh heap sample."""
import http.client
import json
import os
import subprocess
import time
import zlib

import capture
import stored_card

TEXT_SLEEP = 'exercise/x3-text-sleep'
MENU_SLEEP = 'exercise/x3-text-sleep-menu-font'
BOOK_SLEEP = 'exercise/x3-text-sleep-book-font'
X4_SLEEP = 'exercise/x4-text-sleep'
PNG_X3 = 'exercise/x3-text-sleep-png'
PNG_X4 = 'exercise/x4-text-sleep-png'
FALLBACK_X3 = 'exercise/x3-text-sleep-no-cover'
FALLBACK_X4 = 'exercise/x4-text-sleep-no-cover'
LIBRARY = 'exercise/x3-library-sleep'
LIBRARY_ROW = 'exercise/x3-library-sleep-row'
LIBRARY_X4 = 'exercise/x4-library-sleep'
LIBRARY_SLEEP = (LIBRARY, LIBRARY_ROW, LIBRARY_X4)
READER_SLEEP = (TEXT_SLEEP, MENU_SLEEP, BOOK_SLEEP, X4_SLEEP, PNG_X3, PNG_X4, FALLBACK_X3, FALLBACK_X4)
SLEEP = READER_SLEEP + LIBRARY_SLEEP

# CrossPoint 2.1.0 has no Crust cache. The old Text Settings fallback stopped
# before conversion. Successful PNG sleep must add exactly the copy made by
# Display on this board. Keep it in the full inventory for every later pair.
CACHE = '/.crosspoint/sleep_3898301152.ovl'
# Panel, cache length, Display cache SHA-256, published CrossPoint sleep pixels.
PNG_SLEEP = {
    PNG_X3: ('528x792', 156852,
             'ed23adffe48da919df7c1bdf4dbc1de42fe9eed18bc6568a6aa99a49341673ca',
             '04b94857d26ff6782c29c56c544dbb19a95c35e8b0024239cdca12aea9c01c6b'),
    PNG_X4: ('480x800', 144036,
             '4b3edb51e2f27e2583b6f03db9a6ab0a6bf5464307d768a828782c8fa8860d8b',
             'bb5126d46b5085345bc540e79fb7709f684769c398dce270d73d1ed522d2a021'),
}
SPACING = 'exercise/x3-text-spacing-choose'
DICTIONARY = 'exercise/x3-dictionary-choose'
TRANSFER = 'exercise/x3-transfer-ui-font'
POST = 'exercise/x3-transfer-dictionary'
UPDATE = 'exercise/x3-font-download-update'
UI_FONT = (TRANSFER, UPDATE)
SETTINGS = '/.crosspoint/settings.json'
FAMILY = 'NotoSans'
FONT = 'NotoSans_14.cpfont'
UP, DOWN, OK, BACK = 'press:up', 'press:down', 'press:confirm', 'press:back'
READER = [UP, OK, DOWN, DOWN, OK]
SERVER = [DOWN, DOWN, OK, OK, 'wait-log:Web server started']

# Each navigation starts at Home. Never open the book on the dictionary card.
STOPS = {
    **{case: [
        ('page', 'EpubReader', [OK, OK, 'wait-log:Rendered page', 'wait:4']),
        ('menu', 'EpubReaderMenu', [OK]),
        ('text', 'TextSettings', [UP, OK]),
        ('sleep', 'Sleep', ['press:power:1600', 'wait-log:Entering deep sleep']),
    ] for case in READER_SLEEP},
    **{case: [
        ('library', 'Library', ['press:down:75', 'wait-quiet:1', OK] +
         (['wait-quiet:1', DOWN] if case == LIBRARY_ROW else [])),
        ('sleep', 'Sleep', ['press:power:1600', 'wait-log:Entering deep sleep']),
    ] for case in LIBRARY_SLEEP},
    SPACING: [
        ('popup', 'TextSettings', [*READER, OK, OK, OK, DOWN, OK]),
        ('selected', 'TextSettings', [DOWN, OK]),
        ('left', 'Settings', [BACK]),
        ('again', 'TextSettings', [OK, OK, OK]),
    ],
    DICTIONARY: [
        ('reader', 'Settings', READER),
        ('dictionary', 'Settings', [UP] * 4),
        ('chosen', 'Settings', [OK]),
        ('cleared', 'Settings', [OK]),
    ],
    TRANSFER: [
        ('home', 'Home', []),
        ('server', 'CrossPointWebServer', SERVER),
        ('exit', 'Home', [BACK, 'wait:6']),
        ('settings', 'SettingsList', [UP, OK]),
        ('returned', 'Home', [BACK]),
    ],
    POST: [
        ('server', 'CrossPointWebServer', SERVER),
        ('posted', 'CrossPointWebServer', []),
        ('exit', 'Home', [BACK, 'wait:6']),
        ('dictionary', 'Settings', [*READER, UP, UP, UP, UP]),
    ],
    UPDATE: [
        ('home', 'Home', []),
        ('fonts', 'FontDownload', [*READER, DOWN, OK, 'wait-log:Downloaded .* bytes',
                                   'wait-log:FontDownload bands=', 'wait:6']),
        ('finished', 'FontDownload', [OK, 'wait-log:Downloaded .* bytes', 'wait:6']),
        ('back', 'FontDownload', [BACK, 'wait:6']),
    ],
}


def steps(case):
    sequence = ['ready']
    for name, _, buttons in STOPS[case]:
        sequence.extend([*buttons, 'wait-quiet:2', 'shot:' + name, 'heap:' + name])
    return sequence


def update_files(root, port):
    # sd-ui-font stages the public 14 pt file under the three UI size names.
    # The missing original name makes this an update of the active family.
    data = (root / 'assets' / FAMILY / 'NotoSans_8.cpfont').read_bytes()
    family = dict(name=FAMILY, description='Public fixture', scripts=[],
                  files=[dict(name=FONT, size=len(data), crc32=zlib.crc32(data))])
    manifest = dict(version=1, baseUrl=f'http://10.0.2.2:{port}/', scriptGroups=[], families=[family])
    return {'/fonts.json': json.dumps(manifest).encode(), '/' + FONT: data}


def post_dictionary(root, port):
    conn = http.client.HTTPConnection('127.0.0.1', port, timeout=12)
    try:
        body = '{"dictionaryName":1}'
        conn.request('POST', '/api/settings', body, {'Content-Type': 'application/json'})
        response = conn.getresponse()
        result = response.read().decode()
        capture.save(root / 'post.json', dict(request=body, status=response.status, body=result))
        if response.status != 200 or result != 'Applied 1 setting(s)':
            raise ValueError(f'Dictionary POST: {response.status} {result}')
    finally:
        conn.close()


def settings(root):
    for path, data, _ in stored_card.files35(root):
        if path == SETTINGS:
            return data
    raise ValueError(f'Missing {SETTINGS} in {root}')


def run(case, cmd, root, out, err, port):
    env = os.environ.copy()
    if case in (TRANSFER, POST):
        cmd += ['--wifi', '--qemu-arg=-global', '--qemu-arg=esp32_wifi.access-points=on']
        env['X4NET'] = '-nic user,model=esp32_wifi,restrict=on'
        if case == POST:
            env['X4NET'] += f',hostfwd=tcp:127.0.0.1:{port}-:80'
    if case in (SPACING, TRANSFER, *SLEEP):
        subprocess.run(cmd, stdout=out, stderr=err, env=env, check=True)
        return

    # Hold after the relevant heap sample. Save the chosen name before the
    # next Confirm clears it, or make the HTTP request before leaving Wi-Fi.
    sequence = steps(case)
    split = sequence.index('heap:chosen' if case == DICTIONARY else 'heap:server') + 1
    prefix = root / 'before-hold'
    prefix.write_text('\n'.join(sequence[:split]) + '\n')
    cmd[cmd.index('--script') + 1] = prefix
    cmd += ['--hold', '--hold-timeout', '85']
    session = root / 'run'
    with subprocess.Popen(cmd, stdout=out, stderr=err, env=env) as proc:
        try:
            deadline = time.monotonic() + 60
            while not (session / 'session.json').exists():
                if proc.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError(f'Did not reach {sequence[split - 1]} in {root}')
                time.sleep(.1)
            if case == DICTIONARY:
                (root / 'chosen.json').write_bytes(settings(root))
            else:
                post_dictionary(root, port)
            subprocess.run([cmd[0], 'do', '--session', session, *sequence[split:]],
                           timeout=45, check=True, stdout=subprocess.DEVNULL)
        finally:
            if proc.poll() is None:
                # stop waits for the session PID to disappear. Reap it concurrently.
                with subprocess.Popen([cmd[0], 'stop', '--session', session]) as stop:
                    proc.wait(timeout=20)
                    if stop.wait(timeout=20):
                        raise RuntimeError(f'Could not stop {session}')
        if proc.returncode:
            raise RuntimeError(f'Capture failed in {root}')


def sleep_card(case, root):
    import fixtures
    kind = {MENU_SLEEP: '+sd-ui-font', BOOK_SLEEP: '+sd-font'}.get(case, '')
    if case in PNG_SLEEP:
        kind = '-png:rgba-' + PNG_SLEEP[case][0]
    assets = fixtures.prepare(root, 'library+overlay' if case in LIBRARY_SLEEP else 'reader+overlay' + kind)
    # Cover + Transparent falls back to Transparent for the coverless Oracle EPUB.
    mode = 8 if case in (FALLBACK_X3, FALLBACK_X4) else 7
    config = dict(sleepScreen=mode, readerMenuStyle=0, orientation=0, dictionaryName='Oracle')
    if case in LIBRARY_SLEEP:
        config = dict(sleepScreen=7, orientation=0, clockShowInHeader=1, clockFormat=0)
    if case in PNG_SLEEP or case in LIBRARY_SLEEP:
        suite = json.loads((capture.HERE / 'screens.json').read_text())
        config = dict(suite['settings'], screenInverted=0, **config)
    if case == MENU_SLEEP:
        config.update(uiFontFamilyName=FAMILY)
    if case == BOOK_SLEEP:
        config.update(sdFontFamilyName=FAMILY, fontSize=14)
    capture.save(root / 'settings.json', config)
    capture.save(root / 'state.json', dict(showBootScreen=True))
    return assets + [(root / file, '/.crosspoint') for file in ('settings.json', 'state.json')], steps(case)


def check(case, root, shots, logs):
    if case in SLEEP:
        from presentation_faults import page_kept
        if case == MENU_SLEEP:
            capture.check_ui_font(logs, FAMILY)
        if any('left out:' in e['line'] for e in logs):
            raise ValueError('Sleep picture refused')
        if case in PNG_SLEEP:
            _, size, digest, picture = PNG_SLEEP[case]
            if {name: pixels for name, pixels, _ in shots}.get('sleep') != picture:
                raise ValueError('Transparent PNG differs from the published Text Settings picture')
            files = stored_card.record(root)
            caches = {path: value for path, value in files.items() if path.endswith('.ovl')}
            if caches != {CACHE: digest}:
                raise ValueError('Expected the Display overlay cache for this PNG')
            if next(len(data) for path, data, _ in stored_card.files35(root) if path == CACHE) != size:
                raise ValueError('Unexpected overlay cache length')
            return dict(files=files)
        folder = root / 'run/shots'
        page, title = ('library', 'Library') if case in LIBRARY_SLEEP else ('text', 'Text Settings')
        if not page_kept(folder / (page + '.png'), folder / 'sleep.png'):
            raise ValueError(f'Expected the {title} page behind the sleep picture')
        return dict(files=stored_card.record(root))
    saved = json.loads(settings(root))
    result = dict(files=stored_card.record(root))
    pixels = {name: digest for name, digest, _ in shots}
    if case == SPACING:
        if saved.get('lineHeight') != 3:
            raise ValueError('Line spacing was not saved as +30%')
    if case == DICTIONARY:
        chosen = (root / 'chosen.json').read_bytes()
        if json.loads(chosen).get('dictionaryName') != 'Oracle' or 'dictionaryName' in saved:
            raise ValueError('Expected Oracle followed by a cleared dictionary')
        if pixels['chosen'] == pixels['dictionary'] or pixels['cleared'] != pixels['dictionary']:
            raise ValueError('Dictionary row did not change and return to None')
        result['chosen'] = stored_card.digest(chosen)
    if case == POST:
        if saved.get('dictionaryName') != 'Oracle':
            raise ValueError('POST did not save the Oracle folder')
        result['post'] = capture.sha(root / 'post.json')
    if case in UI_FONT:
        if saved.get('uiFontFamilyName') != FAMILY:
            raise ValueError('Lost the active SD UI font')
        if case == TRANSFER:
            # Back restarts the board. Check the new boot, not discovery on entry.
            restart = next((i for i, row in enumerate(logs) if 'Silent restart (target=home)' in row['line']), None)
            if restart is None:
                raise ValueError('Missing restart on leaving File Transfer')
            logs = logs[restart:]
            if pixels['home'] != pixels['exit']:
                raise ValueError('Home changed after leaving File Transfer')
        else:
            path = f'/.fonts/{FAMILY}/{FONT}'
            if result['files'].get(path) != capture.sha(root / 'assets' / FAMILY / 'NotoSans_8.cpfont'):
                raise ValueError(f'Missing or incorrect installed font at {path}')
        capture.check_ui_font(logs, FAMILY)
    return result
