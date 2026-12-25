"""Save and load the complete settings list of a board with every option."""
import gzip
import hashlib
import json
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent


def corpus():
    """One file for each key and value, with the old keys that loading still knows."""
    fixture = json.loads((HERE/'settings-parent.json').read_text())
    keys = {}
    for mode in ['touch', 'changed']:
        keys.update(json.loads(fixture[mode][-2]))
    keys.update(dict.fromkeys(['sleepTimeout', 'lineSpacing', 'doubleClickPwrLight', 'bleRemotes']))
    values = [None, True, False, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 50, 100, 101, 199, 201, 254, 255, 256,
              65535, 65536, 1.5, '1', '', 'KO', 'a\0b', 'x'*200, [], {}, [1]]
    cases = [{}] + [{key: value} for key in keys for value in values]
    # Rules that read more than one key.
    cases += [{'touchReaderControls': a, 'pageTurnGesture': b} for a in range(5) for b in [None, 0, 4]]
    cases += [{'touchReaderControls': a, 'previousPageGesture': b} for a in range(5) for b in [None, 0, 4]]
    cases += [{'sleepTimeout': a, 'sleepTimeoutMinutes': b} for a in range(6) for b in [None, 0, 7, 40]]
    cases += [{'lineSpacing': a, 'lineHeight': b} for a in range(8) for b in [None, 0, 6, 7]]
    cases += [{'doubleClickPwrLight': a, 'doublePwrBtn': b} for a in [None, 0, 1] for b in [None, 0, 6, 10, 11]]
    cases += [{'longPressMenuFunction': a, 'homeButtonLongPressAction': b} for a in range(8) for b in [None, 3, 13]]
    cases += [{'fontFamily': a, 'sdFontFamilyName': b} for a in range(4) for b in ['', 'Alpha', 'y'*31, 'y'*32]]
    cases += [{'extraParagraphSpacing': a, 'paragraphIndentSpaces': b} for a in [0, 1] for b in [None, -1, 3, 6]]
    fronts = ['frontButtonBack', 'frontButtonConfirm', 'frontButtonLeft', 'frontButtonRight']
    cases += [dict(zip(fronts, roles)) for roles in [(3, 2, 1, 0), (1, 1, 2, 3), (0, 1, 2, 2), (4, 1, 2, 3), (1, 0)]]
    return [json.dumps(case) for case in cases]


def loads(exe, mode):
    """The effect of each file: result and log, hash of the saved bytes, and values that differ from the defaults."""
    lines = subprocess.run([exe, mode], input='\n'.join(corpus())+'\n', text=True, capture_output=True, check=True)
    lines = lines.stdout.splitlines()
    assert len(lines) == 2*len(corpus())
    defaults = json.loads(lines[1])
    rows = []
    for head, saved in zip(lines[::2], lines[1::2]):
        state = json.loads(saved)
        rows.append([head, hashlib.sha256(saved.encode()).hexdigest()[:12],
                     {k: state.get(k) for k in {**defaults, **state} if state.get(k) != defaults.get(k)}])
    return rows


def native_list(args):
    """The base list of a parent that still has it, without the rendering activities."""
    src, build = args.source/'src', args.build
    info = (src/'activities/settings/SettingsActivity.h').read_text()
    header = (src/'SettingsList.h').read_text()
    (build/'SaveList.h').write_text('''#pragma once
#include <algorithm>
#include <functional>
#include <span>
#include <vector>
#include <BoardConfig.h>
#include <HomeButtonSettings.h>
#include <KOReaderCredentialStore.h>
namespace BoardConfig { inline bool hasTouch() { return hasHomeKey(); } }
namespace UITheme { inline bool supportsCoverGrid() { return true; } }
inline struct { bool present() const { return true; } } Frontlight;
''' + info[info.index('enum class SettingType'):]
        + header[header.index('inline std::vector<StrId> buildLongPressMenuValues'):header.index('// True if this board')])
    return ['SettingsList.cpp', 'CrossPointSettings.cpp']


def check(args, flags, parent=False):
    src = args.source / 'src'
    build = args.build
    sources = [HERE/'Save.cpp']
    for name in native_list(args) if parent else ['CrossPointSettings.cpp']:
        text = (src/name).read_text().replace('"SettingsList.h"', '"SaveList.h"').replace('"ReaderFontSizes.h"', '"StoreTestFontSizes.h"')
        (build/name).write_text(text)
        sources.append(build/name)
    sources.extend([args.source/'lib/KOReaderSync/KOReaderCredentialStore.cpp',
                    args.source/'lib/Serialization/PersistableStore.cpp',
                    args.source/'lib/Serialization/ObfuscationUtils.cpp',
                    args.source/'test/cmake/xp_ffi_host.cpp', args.archive, build/'base64.o'])
    exe = build/'save'
    compiler = ['c++', '-std=c++20', '-O2', '-DXP_SD_FONT_CATALOG', '-DFREEINK_CAP_FRONTLIGHT=1',
                '-DFREEINK_CAP_HAPTIC=1', '-DFREEINK_CAP_WARMLIGHT=1', '-DFREEINK_DEVICE_PICCO=1',
                '-I'+str(build), *flags]
    subprocess.run([*compiler, *(['-DSAVE_PARENT'] if parent else []), *map(str,sources), '-o',exe], check=True)
    cases = {'defaults': '', 'changed': '', 'touch': '',
             'legacy': '{"lineSpacing":2,"sleepTimeout":4,"language":"KO"}\n{"username":"old","password":"fixture"}\n',
             'damaged': '{"fontSize":\n{"password_obf":\n'}
    actual = {}
    for mode, data in cases.items():
        lines = subprocess.check_output([exe,mode], input=data, text=True).splitlines()
        assert lines[-6:-2] == ['mkdir:/.crosspoint', 'writeFile:/.crosspoint/koreader.json',
                               'mkdir:/.crosspoint', 'writeFile:/.crosspoint/settings.json']
        actual[mode] = lines
    defaults, changed = [json.loads(actual[k][-2]) for k in ('defaults', 'changed')]
    assert [k for k in defaults if defaults[k] == changed[k]] == ['fontFamily']
    for mode in ['defaults', 'changed', 'touch']:
        # Store the complete reload transcript, including migration rewrites.
        data = '\n'.join(actual[mode][-2:]) + '\n'
        actual[mode+'-reload'] = subprocess.check_output([exe,mode], input=data, text=True).splitlines()
        assert actual[mode+'-reload'][0] == '11'
    fixture = HERE/'settings-parent.json'
    effects = {mode: loads(exe, mode) for mode in ['load', 'load-touch']}
    if parent:
        with gzip.GzipFile(build/'load-parent.json.gz', 'wb', mtime=0) as out:
            out.write(json.dumps(effects, ensure_ascii=False, separators=(',', ':')).encode())
        (build/fixture.name).write_text(json.dumps(actual,indent=2,ensure_ascii=False)+'\n')
    else:
        assert actual == json.loads(fixture.read_text())
        print('Settings and KOReader parent bytes and write sequences passed',flush=True)
        expected = json.loads(gzip.decompress((HERE/'load-parent.json.gz').read_bytes()))
        for mode, rows in effects.items():
            assert len(rows) == len(expected[mode])
            for source, row, reference in zip(corpus(), rows, expected[mode]):
                assert row == reference, f'{mode} {source}\nexpected {reference}\nactual {row}'
        print(f'{sum(map(len, effects.values()))} settings files load as in the parent', flush=True)
        # Use the firmware mapping and the Rust owner with instrumented panel and storage leaves.
        text = (src/'activities/settings/TextSettingsStorage.cpp').read_text()
        (build/'TextRows.inc').write_text(
            text[text.index('constexpr uint8_t CrossPointSettings::* FIELDS'):text.index('static_assert(std::size(FIELDS)')]
            + text[text.index('enum class Operation'):text.index('static_assert(sizeof(Fields)')]
            + '''extern "C" void storage(uint8_t op, void* slot, void* data) {
                switch (static_cast<Operation>(op)) {
                case Operation::Construct: *static_cast<void**>(data) = slot; return;
                case Operation::Release: return;
                case Operation::VectorFont: io.emplace_back("load"); return;
                default: assert(false);
            ''' + text[text.index('case Operation::Fields:'):text.index('case Operation::Layout:')] + '}}')
        import os
        archive = os.environ.get('XP_TEST_TEXT_ARCHIVE')
        if not archive:
            import sys
            sys.path.insert(0, str(HERE.parent/'text_settings'))
            import owner
            archive = owner.build(build.resolve()/'owner')
        subprocess.run([*compiler, '-DCROSSPOINT_VECTOR_FONTS=1', HERE/'TextRows.cpp',
                        *(str(archive if x == args.archive else x) for x in sources[1:]),
                        '-o', build/'text-rows'], check=True)
        subprocess.run([build/'text-rows'], check=True)
