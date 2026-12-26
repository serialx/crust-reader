"""Synthetic store scenarios. No input comes from a card or a device."""
import base64
from copy import deepcopy
import json
from pathlib import Path
import subprocess
import zlib

HERE = Path(__file__).resolve().parent
KEY = bytes.fromhex('02112280feff')  # test/settings_store/stubs/esp_mac.h
PLAIN = b'generated-' * 5
NATIVE = ('settings', 'state', 'ko', 'tokens', 'lcp', 'opds')
OWNERS = ('settings', 'state', 'ko')
FAULTS = ('mkdir', 'openw', 'short', 'full', 'sync', 'close', 'rename1', 'rename2', 'remove', 'rollback')


def hidden(value, key=KEY):
    return base64.b64encode(bytes(c ^ key[i % 6] for i, c in enumerate(value))).decode()


def settings(board):
    # This checked-in synthetic fixture supplies only the setting names and values.
    fixture = json.loads((HERE.parent / 'settings_store/settings-parent.json').read_text())
    record = json.loads(fixture['touch' if board == 'touch' else 'changed'][-2])
    record['publisherFonts'] = 2
    return record


def seeds():
    headers = [dict(name=f'X-{i}', value_obf=hidden(PLAIN + bytes([65 + i]))) for i in range(2)]
    return {
        'settings': settings('keys'),
        'state': dict(openEpubPath='/' + 'sample-' * 6 + '.epub', sleepLcgCount=131075,
                      sleepLcgState=4294967295, sleepOverlayLcgCount=65538, sleepOverlayLcgState=2147483648,
                      readerActivityLoadCount=3, lastSleepFromReader=True, showBootScreen=False),
        'recent': dict(books=[dict(path='fixture', title='책 ' * 12, author='test', coverBmpPath='/fake.bmp')]),
        'ko': dict(cfgVersion=3, username='fixture', password_obf=hidden(PLAIN),
                   serverUrl='https://example.invalid/sync/', serverType=2, matchMethod=1,
                   sendMetadata=True, syncClippings=True, syncOnSleep=True, syncBehavior=1, headers=headers),
        'wifi': dict(lastConnectedSsid='fixture', credentials=[dict(ssid='fixture', password_obf=hidden(PLAIN),
                     password_len=len(PLAIN), password_crc32=zlib.crc32(PLAIN))]),
        'opds': dict(servers=[dict(name='Test', url='https://example.invalid/catalog/', username='fixture',
                                   password_obf=hidden(PLAIN), headers=headers)]),
        'tokens': dict(tokens=[dict(url='fixture', access_obf=hidden(PLAIN),
                                   refresh_obf=hidden(PLAIN[::-1]), refresh_url='https://example.invalid/auth')]),
        'lcp': dict(passphrases=[dict(provider='fixture', key_obf=hidden(b'b' * 64))]),
        'device': dict(device_id='fixture', priv_obf=hidden(b'c' * 64)),
    }


def payload(value):
    if value is None:
        return '-'
    if not isinstance(value, bytes):
        value = json.dumps(value, ensure_ascii=False, separators=(',', ':')).encode()
    return value.hex() or '_'


def case(store, value, ops='load save', *, board='keys', backup=None):
    return f'{board} {store} {payload(value)} {payload(backup)} {ops}'


def values(name, original):
    yield from (None, False, True, {}, [], -1, 0, 1, 1.5, '1', '', 'a\0b', '한"\\\n')
    if isinstance(original, int):
        yield from range(2, 16)
        yield from (30, 31, 32, 39, 40, 41, 49, 50, 99, 100, 101, 103, 104, 105, 199, 200, 201,
                    254, 255, 256, 65535, 65536, 2147483647, 4294967295, 4294967296)
    if isinstance(original, list):
        for n in (1, 2, 3, 4, 5, 7, 8, 9, 10, 11):
            yield original[:1] * n
        yield [None, {}, False, original[0]]
    if name.endswith('_obf'):
        # Change one valid digit without changing decoded length, then break the alphabet.
        yield ('A' if original[0] != 'A' else 'B') + original[1:]
        yield '!' + original[1:]
        yield original[:-1]
        correct = bytes(c ^ KEY[i % 6] for i, c in enumerate(base64.b64decode(original)))
        yield hidden(correct, b'wrong!')
        for n in (1, 47, 48, 49, 63, 64, 65, 2047, 2048, 2049):
            yield hidden(b'x' * n)
    if isinstance(original, str):
        for n in (17, 18, 19, 31, 32, 33, 63, 64, 65, 127, 128, 129, 2049):
            yield 'x' * n
    yield 'x' * 257


def changes(obj, key=''):
    """Mutate nested keys independently, including both header slots and BLE bindings."""
    if isinstance(obj, dict):
        yield {**obj, 'unknown': [{'nested': 2}]}
        for name, item in obj.items():
            yield {k: v for k, v in obj.items() if k != name}
            for x in values(name, item):
                yield {**obj, name: x}
            for x in changes(item, name):
                yield {**obj, name: x}
    if isinstance(obj, list):
        for i, item in enumerate(obj):
            for x in changes(item, key) if isinstance(item, dict) else values(key, item):
                yield obj[:i] + [x] + obj[i + 1:]


def migrations():
    # Remove the successor so each branch can independently cause a write.
    for board in ('keys', 'touch'):
        source = settings(board)
        for old, new, limit in [('lineSpacing', 'lineHeight', 7), ('sleepTimeout', 'sleepTimeoutMinutes', 6),
                                ('doubleClickPwrLight', 'doublePwrBtn', 3)]:
            for value in [*range(limit), None, 'bad', 255, 256, 'x' * 257]:
                legacy = dict(source, **{old: value})
                yield board, 'settings', legacy
                del legacy[new]
                yield board, 'settings', legacy
        for family in (0, 1, 2, 3, 255):
            yield board, 'settings', dict(source, fontFamily=family, sdFontFamilyName='')
        for gap in (0, 1):
            old = dict(source, extraParagraphSpacing=gap)
            del old['paragraphIndentSpaces']
            yield board, 'settings', old
        if board == 'touch':
            for code in range(8):
                old = dict(source, longPressMenuFunction=code)
                del old['homeButtonLongPressAction']
                yield board, 'settings', old
            for mode in range(5):
                old = dict(source, touchReaderControls=mode)
                del old['pageTurnGesture'], old['previousPageGesture']
                yield board, 'settings', old
    yield 'keys', 'state', dict(recentSleepImages=[1, 2], recentSleepPos=1, recentSleepFill=2,
                                lastSleepImage=2, recentSleepOverlays=[3])
    for cfg in (None, 0, 1, 2, 3, 4):
        for url in ('', 'https://sync.crosspointreader.com/', 'example.invalid'):
            for credential in ({}, dict(username='fixture', password=PLAIN.decode()),
                               dict(username='fixture', password_obf=hidden(PLAIN))):
                row = dict(credential, serverUrl=url, syncBehavior=1)
                if cfg is not None:
                    row['cfgVersion'] = cfg
                yield 'keys', 'ko', row
    for store, rows in [('ko', None), ('wifi', 'credentials'), ('opds', 'servers')]:
        for encoded in (None, '', '!', hidden(PLAIN)):
            for plain in ('', 'x' * 64, 'x' * 65, 'x' * 2049, None, 1, {}):
                doc = deepcopy(seeds()[store])
                row = doc[rows][0] if rows else doc
                row['password'] = plain
                if encoded is None:
                    del row['password_obf']
                else:
                    row['password_obf'] = encoded
                if store == 'wifi':
                    del row['password_len'], row['password_crc32']
                yield 'keys', store, doc


def upgrades():
    return dict(settings={}, ko=dict(username='fixture', password=PLAIN.decode()),
                wifi=dict(credentials=[dict(ssid='fixture', password=PLAIN.decode())]),
                opds=dict(servers=[dict(name='fixture', password=PLAIN.decode())]))


def inputs():
    for name, doc in seeds().items():
        raw = bytes.fromhex(payload(doc))
        yield case(name, doc, 'load save load')
        for bad in (None, b'', b'{', raw[:-1], raw[:len(raw) // 2], b'{"a":"\xff"}', b'{"a":]',
                    b'[' * 32 + b']' * 32, b'null', [], {}, b'{}' + b' ' * 49998, b'{}' + b' ' * 49999):
            yield case(name, bad)
        for board in (('touch', 'keys') if name == 'settings' else ('keys',)):
            for value in changes(settings(board) if name == 'settings' else doc):
                yield case(name, value, board=board)
        for fault in ('openr', 'read'):
            yield case(name, doc, 'load load@' + fault + ' save')
        yield case(name, None, backup=doc)
        yield case(name, doc, 'load save load', backup={})
        yield case(name, doc, 'save@rename1 load', backup={})
        yield case(name, None, 'save load')
        for fault in FAULTS:
            yield case(name, doc, f'load save@{fault} load')
        if name in NATIVE:
            yield case(name, doc, 'load@lock save@lock')
        if name in OWNERS:
            yield case(name, doc, 'load owner@lock')
        if name in ('recent', 'wifi', 'opds', 'tokens', 'lcp'):
            root = next(k for k, v in doc.items() if isinstance(v, list))
            row = doc[root][0]
            field = next(iter(row))
            full = {root: [dict(row, **{field: str(i)}) for i in range(11)]}
            for prefix in (('', 'browser-') if name in ('opds', 'tokens', 'lcp') else ('',)):
                yield case(name, full, f'load {prefix}put save')
                yield case(name, {}, f'load {prefix}erase {prefix}put {prefix}put {prefix}erase save')
                yield case(name, doc, f'load {prefix}put@full save {prefix}erase@full save')
    yield case('settings', {}, board='plugin')
    yield case('settings', None, 'pair')
    yield case('settings', {}, 'pair@rename2')
    for board, name, doc in migrations():
        yield case(name, doc, 'load save load', board=board)
    for name, doc in upgrades().items():
        for fault in FAULTS:
            yield case(name, doc, f'load@{fault} save')
    # The legacy parser accepts raw bytes only at selected identity/display paths.
    for name, doc in seeds().items():
        if name == 'settings':
            doc.update(opdsServerUrl='old', opdsUsername='old')
        for value in changes(doc):
            # Substitute one JSON string payload, preserving all surrounding keys.
            raw = bytes.fromhex(payload(value))
            if b'"a\\u0000b"' in raw:
                yield case(name, raw.replace(b'"a\\u0000b"', b'"a\xffb"'))
    for n in (0, 1, 63, 64, 65):
        plain = b'w' * n
        row = dict(ssid='fixture', password_obf=hidden(plain), password_len=n, password_crc32=zlib.crc32(plain))
        yield case('wifi', dict(credentials=[row]))
        yield case('wifi', dict(credentials=[dict(row, password_obf=hidden(plain, b'wrong!'))]))
    for n in (0, 1, 31, 32, 33, 64):
        yield case('secret', bytes(range(n)), 'get get')
    yield case('secret', None, 'get get')
    for fault in ('open', 'read', 'set', 'commit'):
        yield case('secret', None, f'get@{fault} get get')


def sweeps():
    """Measure each owner on populated input, upgrade saves and mutations separately."""
    for name, doc in seeds().items():
        yield case(name, doc, 'load save')
        if name in OWNERS:
            yield case(name, doc, 'load owner')
        if name in ('recent', 'wifi', 'opds', 'tokens', 'lcp'):
            for prefix in (('', 'browser-') if name in ('opds', 'tokens', 'lcp') else ('',)):
                yield case(name, {}, f'load {prefix}put')
                yield case(name, doc, f'load {prefix}erase')
                yield case(name, doc, f'load {prefix}update' if name == 'opds' else f'load {prefix}put')
    for name in ('tokens', 'lcp'):
        yield case(name, seeds()[name], 'load browser-get')
    yield case('ko', seeds()['ko'], 'load erase')
    yield case('settings', {}, 'load', board='plugin')
    for name, doc in upgrades().items():
        yield case(name, doc, 'load')
    yield case('opds', upgrades()['opds'], 'reload')
    yield case('opds', seeds()['opds'], 'reload')
    yield case('settings', settings('touch'), board='touch')


def generated(reference):
    cases = list(sweeps())
    output = subprocess.check_output([reference, '--counts'], input='\n'.join(cases) + '\n', text=True)
    counts = iter(output.splitlines())
    yield from inputs()
    for line in cases:
        yield line
        words = line.split()
        for i in range(4, len(words)):
            numbers = [int(x) for x in next(counts).split()]
            if len(numbers) != 3 or min(numbers) < 0 or not sum(numbers):
                raise ValueError('invalid allocation counts')
            for kind, n in zip(('str', 'rust', 'cpp'), numbers):
                for point in range(n):
                    # The last save reveals mutations left live by a failed command.
                    yield ' '.join(words[:i + 1]) + f'@{kind}{point}' + ('' if kind == 'cpp' else ' save')
    if next(counts, None) is not None:
        raise ValueError('extra allocation counts')
