#!/usr/bin/env python3
"""Compile the actual store facades with deterministic storage/crypto leaves."""
import argparse
import base64
import gzip
import json
import shutil
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import generated_i18n_directory
import save



def device_cases():
    """LcpDevice.cpp identity saves and lazy loads, with synthetic values."""
    def h(s):
        return s.encode().hex()

    priv = 'e5' * 32
    good = '{"device_id":"dev-1","priv_obf":"AAAA"}'
    cases = [dict(save=[h(i), h(p)]) for i, p in [('urn:uuid:0001', priv), ('', ''), ('a"b\\', priv[:10]), ('x' * 300, priv)]]
    for file in [None, '', '{', '[]', 'null', '{}', good, '{"device_id":"only"}', '{"priv_obf":"' + 'A' * 200 + '"}',
                 '{"device_id":7,"priv_obf":true}', '{"device_id":"dev-2","priv_obf":"!!!"}']:
        cases.append(dict(load=None if file is None else h(file), prior=[h('old-id'), h(priv)]))
    return cases

def credential_cases():
    """Writes of the OPDS browser: persistTokens and the LCP passphrase.

    Keys are tokenKey() values of the test/opds_client servers. Token values
    are the ones its cases persist, plus limits and JSON escapes. Each case
    runs from its seed, with and without a failing SD write.
    """
    def h(s):
        return s.encode().hex()

    def tok(key, access='', refresh='', endpoint=''):
        return [h(key), h(access), h(refresh), h(endpoint)]

    def pas(provider, key):
        return [h(provider), h(key)]

    user = 'r+ \u00e9'
    k1 = 'https://a.test/feed\x1f' + user
    k2 = 'https://a.test/feed\x1f'
    k3 = 'HTTPS://x@A.TEST:443/feed\x1f' + user
    k4 = 'http://a.test/feed\x1f' + user
    rotated = ('new', 'rotated', 'https://a.test/session')
    kept = ('new', 'refresh +%', 'https://a.test/session')
    implicit = ('demo+&', '', '')
    password = ('access', '', '')
    plain = ('new', 'rotated', 'http://a.test/session')
    hexkey = 'a1' * 32
    cases = [
        dict(seed=[], writes=[tok(k1, *rotated)]),
        dict(seed=[], writes=[tok(k2, *kept), tok(k2, *kept)]),
        dict(seed=[tok(k1, 'old', 'refresh +%', 'https://a.test/session')], writes=[tok(k1, *kept), tok(k1, *rotated)]),
        dict(seed=[tok(k1, 'old', 'r', 'https://a.test/session')], writes=[tok(k1)]),
        dict(seed=[], writes=[tok(k3)]),
        dict(seed=[tok(k1, *rotated), tok(k4, *plain)], writes=[tok(k3, *implicit), tok(k4, *password), tok(k1)]),
        dict(seed=[tok(f'https://s{i}.test/\x1fu', 'a', 'b', 'c') for i in range(8)], writes=[tok(k1, *rotated), tok(k2, *kept)]),
        dict(seed=[], writes=[tok(k1, 'x' * 2048, 'y' * 4096, 'https://a.test/' + 'z' * 600)]),
        dict(seed=[], writes=[tok(k1, 'a"b\\c\n\u0001', '\u00ff\u4e2d', '')]),
        dict(seed=[], writes=[pas('provider.test', hexkey)]),
        dict(seed=[pas('provider.test', hexkey)], writes=[pas('provider.test', hexkey), pas('provider.test', 'b2' * 32)]),
        dict(seed=[pas(f'p{i}.test', hexkey) for i in range(8)], writes=[pas('new.test', 'c3' * 32), pas('p3.test', hexkey)]),
        dict(seed=[], writes=[pas('pr\u00f6vider "\u4e2d"', hexkey), pas('', hexkey)]),
        dict(seed=[tok(k1, *rotated), pas('provider.test', hexkey)], writes=[tok(k1, *kept), pas('provider.test', 'd4' * 32), tok(k1)]),
    ]
    return cases

def corpus():
    cases = {}
    templates = {
        'settings': {'fontFamily': 2, 'fontSize': 0, 'touchReaderControls': 3, 'frontButtonBack': 2, 'sleepTimeout': 4, 'language': 'KO', 'longPressMenuFunction': 5},
        'state': {'recentSleepImages': [1, 2, 65535, '3', -1], 'recentSleepPos': 255, 'recentSleepFill': 20, 'lastSleepImage': 8},
        'recent': {'books': [{'path': '/a', 'title': '한글 é', 'author': 'A', 'coverBmpPath': '/cache/a'}, None, 1]},
        'wifi': {'credentials': [{'ssid': 'first', 'password': 'secret'}, {'ssid': 'empty', 'password': ''}, {'ssid': 'crc', 'password_len': 1, 'password_crc32': 0}]},
        'opds': {'servers': [{'name': 'one', 'url': 'http://local', 'password': 'secret', 'headers': [{'name': 'X', 'value_obf': 'AAAA'}]}]},
        'tokens': {'tokens': [{'url': 'a', 'access_obf': 'AAAA', 'refresh_obf': 'AAAA', 'refresh_url': 'b'}, {'url': ''}]},
    }
    for kind, obj in templates.items():
        encoded = json.dumps(obj, ensure_ascii=False, separators=(',', ':'))
        inputs = ['', '{}', 'null', '[]', 'true', '0', '"s"', encoded]
        inputs += [encoded[:i] for i in range(len(encoded))]
        inputs += [encoded[:i] + '?' + encoded[i+1:] for i in range(len(encoded))]
        key = next(iter(obj))
        for value in [None, False, -1, 256, 'text', {}, [], [None] * 20]:
            inputs.append(json.dumps({key: value}))
        if kind == 'wifi':
            for length in [None, -1, 0, 64, 65, 4294967295, '1', True, 1.5]:
                for checksum in [None, -1, 0, 4294967295, '1', True]:
                    inputs.append(json.dumps({'credentials': [{'ssid': 'x', 'password': 'a', 'password_len': length, 'password_crc32': checksum}]}))
            for password in ['', 'x' * 64, 'x' * 65, 'x' * 2048]:
                inputs.append(json.dumps({'credentials': [{'ssid': 'x', 'password': password}]}))
        cases[kind] = inputs
    # Old rings above load as empty cycles. Exercise the upstream packed words independently.
    cases['state'] += [
        json.dumps({'openEpubPath': '/책.epub', 'sleepLcgCount': 131075, 'sleepLcgState': 4294967295,
                    'sleepOverlayLcgCount': 65538, 'sleepOverlayLcgState': 2147483648,
                    'readerActivityLoadCount': 3, 'lastSleepFromReader': True, 'showBootScreen': False}),
        *[json.dumps({key: value}) for key in ('sleepLcgCount', 'sleepLcgState', 'sleepOverlayLcgCount',
                                              'sleepOverlayLcgState')
          for value in (None, -1, 0, 65536, 4294967295, 4294967296, '12', True, 1.5)],
    ]
    cases['settings'] += [json.dumps({key: value}) for key in ['sleepScreen', 'wordSpacing', 'fontSize', 'fontFamily', 'frontButtonBack', 'touchReaderControls', 'sleepTimeout', 'paragraphIndentSpaces', 'longPressMenuFunction', 'shortPwrBtn', 'keyboardLayouts', 'language', 'opdsDownloadFolder'] for value in [None, True, -1, 0, 1, 2, 3, 4, 5, 6, 7, 255, 256, 65535, 65536, 'KO', [], {}, 'x'*128]]
    cases['settings-home'] = cases['settings']
    for n in [2047, 2048, 2049]:
        encoded = base64.b64encode(b'x' * n).decode()
        cases['tokens'].append(json.dumps({'tokens': [{'url': 'limit', 'access_obf': encoded, 'refresh_obf': encoded}]}))
    cases['obf'] = ['', '!', '====', 'AA', 'AAA', 'AAAA', 'AA==', 'AAA=', 'AA A', 'AAAA ', 'AAAA\t', 'AA=A']
    cases['obf'] += [base64.b64encode(bytes(range(i))).decode() for i in range(100)]
    cases['actions'] = ['0', '1']
    cases['buffer'] = [str(i) for i in range(100)]
    return cases

def expected_log(entry):
    # The stored fixtures predate redaction. Compare actual diagnostics verbatim.
    if entry.startswith('DBG:WCS:'):
        return entry.partition(' for: ')[0]
    if entry.startswith('ERR:WCS:Discarding '):
        prefix, marker, detail = entry.partition(' for ')
        if marker:
            return prefix + (' (' + detail.rsplit(' (', 1)[1] if ' (' in detail else '')
    return entry


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--source', type=Path, default=ROOT)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--arduinojson', type=Path, required=True)
    p.add_argument('--mbedtls', type=Path, required=True)
    p.add_argument('--archive', type=Path, required=True)
    p.add_argument('--record', type=Path)
    p.add_argument('--record-scaling', type=Path)
    p.add_argument("--record-settings-parent", action="store_true")
    p.add_argument('--golden', type=Path, default=HERE/'golden.json.gz')
    args = p.parse_args()
    args.build.mkdir(parents=True, exist_ok=True)
    # Instrument a private dependency copy; count actual linked-list traversal.
    json_source = args.build/'arduinojson'
    shutil.copytree(args.arduinojson, json_source, dirs_exist_ok=True)
    collection = json_source/'ArduinoJson/Collection/CollectionImpl.hpp'
    implementation = collection.read_text()
    marker = 'inline void CollectionIterator::next(const ResourceManager* resources) {'
    assert implementation.count(marker) == 1
    collection.write_text(implementation.replace(marker, marker + '\n  ++::store_test_list_steps;'))
    counter = args.build/'ListSteps.h'
    counter.write_text('#pragma once\n#include <cstddef>\ninline std::size_t store_test_list_steps = 0;\n')
    # The store facades and the archive must share one StrId numbering.
    i18n = generated_i18n_directory(args.archive)
    includes = [HERE/'stubs', args.source/'src', args.source/'lib/Serialization', args.source/'lib/KOReaderSync', ROOT/'src', ROOT/'test/web_jobs/native', ROOT/'lib/HttpHeader', ROOT/'lib/Epub', i18n, ROOT/'lib/BlePageTurner/include', ROOT/'freeink-sdk/libs/network/BleKeyboardHost/include', ROOT/'rust/crates/xp-ffi/include', json_source, args.mbedtls/'include', args.mbedtls/'library', ROOT/'test/sync_golden/stubs']
    flags = [f'-I{x}' for x in includes]
    subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', 'cc', '-c', str(args.mbedtls/'library/base64.c'), *flags, '-DMBEDTLS_CONFIG_FILE="oracle_mbedtls.h"', '-o', str(args.build/'base64.o')], check=True)
    if sys.platform != 'darwin':
        md5 = ROOT / "freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c"
        obj = args.build / 'md5.o'
        subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', 'cc', '-c', md5, '-o', obj], check=True)
        flags.extend([f'-I{ROOT}', str(obj)])
    save.check(args, flags, args.record_settings_parent)
    if args.record_settings_parent:
        return
    sources = [HERE/'Oracle.cpp', *[args.source/'src'/f'{name}.cpp' for name in ['CrossPointState', 'RecentPhysical', 'WifiCredentialStore', 'OpdsServerStore']], args.source/'lib/KOReaderSync/KOReaderCredentialStore.cpp', args.source/'lib/KOReaderSync/KOReaderStorage.cpp', args.source/'lib/Serialization/PersistableStore.cpp', args.source/'lib/Serialization/ObfuscationUtils.cpp']
    if (args.source / 'test/settings_store/SyncDevice.h').is_file():
        flags.append('-DXP_SYNC_DEVICE')
        sources = [path for path in sources if path.parent.name != 'KOReaderSync']
    if (args.source / 'test/settings_store/LegacyCodec.cpp').is_file():
        sources.append(HERE / 'LegacyCodec.cpp')
    settings = (args.source/'src/CrossPointSettings.cpp').read_text().replace('\"ReaderFontSizes.h\"', '\"StoreTestFontSizes.h\"')
    settings_source = args.build/'CrossPointSettings.cpp'
    settings_source.write_text(settings)
    # Same allocator and file locks as the shipping credential owners.
    sources += [settings_source, ROOT/'src/OpdsBrowserStores.cpp', ROOT/'test/cmake/xp_ffi_host.cpp', args.archive]
    subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', 'c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_FAULT_INJECTION', '-O2', '-include', str(counter), '-DARDUINOJSON_ENABLE_ARDUINO_STRING=0', '-DARDUINOJSON_ENABLE_ARDUINO_STREAM=0', '-DARDUINOJSON_ENABLE_ARDUINO_PRINT=0', *flags, *map(str, sources), str(args.build/'base64.o'), '-o', str(args.build/'oracle')], check=True)
    lines = ''.join(json.dumps(case) + '\n' for case in credential_cases())
    results = [json.loads(line) for line in subprocess.check_output([str(args.build/'oracle'), 'opds-credentials'], input=lines, text=True).splitlines()]
    assert len(results) == lines.count('\n') and all(r['valid'] for r in results)
    print(f"OPDS token and LCP passphrase files matched native bytes after {sum(r['writes'] for r in results)} writes", flush=True)
    lines = ''.join(json.dumps(case) + '\n' for case in device_cases())
    results = [json.loads(line) for line in subprocess.check_output([str(args.build/'oracle'), 'lcp-device'], input=lines, text=True).splitlines()]
    assert len(results) == lines.count('\n') and all(r['valid'] for r in results)
    print(f"LCP device identity file matched native bytes and fields in {len(results)} cases", flush=True)
    visits = subprocess.check_output([str(args.build/'oracle'), 'opds-visits'], input=b'1\n')
    assert json.loads(visits)['valid']
    print('OPDS visit storage matched native bytes, order and write failures', flush=True)
    released = subprocess.check_output([str(args.build/'oracle'), 'released-settings'], input=b'1\n')
    assert json.loads(released)['valid']
    faults = subprocess.check_output([str(args.build/'oracle'), 'failed-save'], input=b'1\n')
    assert json.loads(faults)['valid']
    print('9 store facades retained file bytes on every injected output failure and rejected every truncated prefix', flush=True)
    # d2d3e5f7 Oracle.cpp. Recents never rewrite on load, even for legacy
    # inputs. Read the exact bytes emitted by the parent back a second time.
    for i, case in enumerate(json.loads((HERE/'recent-parent.json').read_text())):
        source, expected = case['source'], case['state']
        lines = subprocess.check_output([str(args.build/'oracle'), 'recent'],
                                        input=source+'\n'+expected+'\n', text=True).splitlines()
        first, second = map(json.loads, lines)
        assert first['ok'] == case['ok'] and first['state'] == expected and first['file'] == source, i
        assert second['ok'] and second['state'] == second['file'] == expected, i
        assert 'writeFile:/.crosspoint/recent.json' not in first['io'] + second['io']
    print('Recent book parent bytes passed', flush=True)
    # d22fe560 Oracle.cpp, with the fixed MAC in stubs/esp_mac.h. The parent
    # also read each emitted file back unchanged. Compare exact bytes in both directions.
    for i, case in enumerate(json.loads((HERE/'wifi-parent.json').read_text())):
        source = json.dumps(case['source'], separators=(',', ':'))
        expected = case['state']
        lines = subprocess.check_output([str(args.build/'oracle'), 'wifi'],
                                        input=source+'\n'+expected+'\n', text=True).splitlines()
        first, second = map(json.loads, lines)
        assert first['ok'] and first['state'] == expected, f'Wi-Fi parent output {i}'
        assert first['file'] == (expected if case['rewrite'] else source), f'Wi-Fi migration {i}'
        assert second['ok'] and second['state'] == second['file'] == expected, f'Wi-Fi reload {i}'
        assert 'writeFile:/.crosspoint/wifi.json' not in second['io']
    print('Wi-Fi parent bytes and migrations passed', flush=True)
    actual = {}
    for kind, inputs in corpus().items():
        run = subprocess.run([str(args.build/'oracle'), kind], input='\n'.join(inputs)+'\n', text=True, capture_output=True, check=True)
        actual[kind] = [json.loads(line) for line in run.stdout.splitlines()]
        assert len(actual[kind]) == len(inputs)
    if args.record:
        with gzip.open(args.record, 'wt') as out: json.dump(actual, out, ensure_ascii=False)
    else:
        with gzip.open(args.golden, 'rt') as stream: expected = json.load(stream)
        for kind, results in actual.items():
            for i, result in enumerate(results):
                before = result.pop('before', None)
                if before is not None and not result.get('ok', True):
                    assert before == result['state'], f'{kind} case {i} partially applied'
                reference = expected[kind][i].copy()
                if 'logs' in reference:
                    reference['logs'] = [expected_log(entry) for entry in reference['logs']]
                # The old JSON allocator tracked the released DOM, which is gone.
                reference.pop('jsonAllocations', None)
                reference.pop('jsonPeak', None)
                if kind in ('settings', 'settings-home'):
                    # Upstream adds these defaults and resaves absent side orientation.
                    state = reference['state'].replace('"pluginsEnabled":',
                        '"sideButtonFollowOrientation":0,"showFileExtensions":1,"libraryRecentOpenedOnly":0,'
                        '"vocabularyHistoryEnabled":0,"publisherFonts":1,"pluginsEnabled":').replace(
                        '"language":', '"doublePwrBtn":0,"language":')
                    reference['state'] = state
                    if reference['ok']:
                        reference['file'] = state
                    # The golden list held a few rows. Save.cpp compares complete files.
                    rows, file = json.loads(state), result['file']
                    result['file'] = state if file == result['state'] else file
                    saved = json.loads(result['state'])
                    assert rows == {k: saved.get(k) for k in rows}, (kind, i, state, saved)
                    result['state'] = state
                if before is not None and not result.get('ok', True) and not reference.get('ok', True):
                    # Syntax errors can be detected earlier by the strict grammar.
                    def normalize(row):
                        return [entry.split('JSON parse error in ')[0] + 'JSON parse error' if
                                'JSON parse error in ' in entry else entry for entry in row['logs']]
                    result['logs'] = normalize(result)
                    reference['logs'] = normalize(reference)
                if result != reference:
                    if kind in ('wifi', 'actions'):
                        raise AssertionError(f'{kind} case {i} differs from the redacted fixture')
                    raise AssertionError(f'{kind} case {i}: {corpus()[kind][i]!r}\nexpected {expected[kind][i]}\nactual {result}')
    print(f'{sum(map(len, actual.values()))} cases passed', flush=True)
    migrations = [
        ({}, 0), ({'doubleClickPwrLight': 1}, 10), ({'doubleClickPwrLight': 0}, 0),
        ({'doubleClickPwrLight': 1, 'doublePwrBtn': 5}, 5), ({'doublePwrBtn': 11}, 0),
        ({'doublePwrBtn': 10, 'sideButtonFollowOrientation': 1, 'uiFontFamilyName': '가'*42,
          'dictionaryName': '한'*42+'x', 'libraryRecentOpenedOnly': 1, 'showFileExtensions': 0,
          'vocabularyHistoryEnabled': 1, 'publisherFonts': 2}, 10),
    ]
    rows = subprocess.check_output([str(args.build/'oracle'), 'settings'],
        input=''.join(json.dumps(doc) + '\n' for doc, _ in migrations), text=True).splitlines()
    assert len(rows) == len(migrations)
    for row, (doc, expected) in zip(rows, migrations):
        result = json.loads(row)
        assert result['ok']
        state = json.loads(result['state'])
        assert state['doublePwrBtn'] == expected and 'doubleClickPwrLight' not in state
        assert state['sideButtonFollowOrientation'] == doc.get('sideButtonFollowOrientation', 0)
        for key, value in doc.items():
            if key not in ('doubleClickPwrLight', 'doublePwrBtn'):
                assert state[key] == value, key
    print(f'{len(rows)} settings migration cases passed', flush=True)
    layout = [({}, 2), *[({'lineSpacing': n}, n + 1 if n < 6 else 2) for n in range(8)],
              ({'lineSpacing': 255}, 2), ({'lineSpacing': -1}, 2), ({'lineSpacing': '2'}, 2),
              ({'lineHeight': None, 'lineSpacing': 0}, 1),
              *[({'lineHeight': n, 'lineSpacing': 2}, n) for n in range(7)]]
    rows = subprocess.run([str(args.build/'oracle'), 'reader-layout'],
                          input=''.join(json.dumps(doc) + '\n' for doc, _ in layout),
                          text=True, capture_output=True, check=True).stdout.splitlines()
    assert len(rows) == len(layout)
    for row, (doc, expected) in zip(rows, layout):
        result = json.loads(row)
        state = json.loads(result['state'])
        assert state['lineHeight'] == expected and 'lineSpacing' not in state, (doc, state)
        assert abs(result['multiplier'] - [1, 1.1, 1.2, 1.3, 1.45, 1.6, 1.75][expected]) < 0.00001
    print(f'{len(rows)} reader line-height migration cases passed', flush=True)
    borrowed = subprocess.run([str(args.build/'oracle'), 'wifi-borrowed'],
                              input='3\n7\n1024\n', text=True, capture_output=True, check=True)
    assert all(json.loads(line)['valid'] for line in borrowed.stdout.splitlines())
    assert len(borrowed.stdout.splitlines()) == 3
    print('3 borrowed Wi-Fi store cases passed', flush=True)
    display = subprocess.check_output([str(args.build/'oracle'), 'recent-display'], input=b'1\n')
    assert json.loads(display.decode('utf-8', 'surrogateescape'))['valid'], 'Recent-book identity or display text changed'
    scaling = {}
    for kind in ['tokens-null', 'tokens-empty', 'wifi-invalid']:
        sizes = [256, 512, 1024, 2048, 4096]
        run = subprocess.run([str(args.build/'oracle'), 'scaling-' + kind],
                             input='\n'.join(map(str, sizes))+'\n',
                             text=True, capture_output=True, check=True)
        results = [json.loads(line) for line in run.stdout.splitlines()]
        assert len(results) == len(sizes)
        for n, result in zip(sizes, results):
            assert result['valid'], (kind, n, result)
            steps = result.pop('steps')
            print(f'{kind} prefix={n}: {steps} list steps', flush=True)
            assert steps <= 24 * (n + 1) + 128, (kind, n, steps)
        scaling[kind] = results
    if args.record_scaling:
        with gzip.open(args.record_scaling, 'wt') as out:
            json.dump(scaling, out, ensure_ascii=False)
    else:
        with gzip.open(HERE/'scaling-golden.json.gz', 'rt') as stream:
            expected = json.load(stream)
        for results in expected.values():
            for row in results:
                row.pop('jsonAllocations')
                row.pop('jsonPeak')
                row['logs'] = [expected_log(entry) for entry in row['logs']]
        assert scaling == expected, 'Scaling state or diagnostics changed'


if __name__ == '__main__': main()
