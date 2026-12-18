"""Compile the board-dependent base list without pulling in rendering activities."""
import json
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent


def check(args, flags, parent=False):
    src = args.source / 'src'
    build = args.build
    info = (src/'activities/settings/SettingsActivity.h').read_text()
    header = (src/'SettingsList.h').read_text()
    # Use production descriptor constructors and board conditions. Omit UI-only helpers.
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
''' + info[info.index('enum class SettingType'):info.index('enum class ControlsGroup')]
        + header[header.index('inline std::vector<StrId> buildLongPressMenuValues'):header.index('// True if this board')])
    sources = [HERE/'Save.cpp']
    for name in ['SettingsList.cpp', 'CrossPointSettings.cpp']:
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
    if parent:
        (build/fixture.name).write_text(json.dumps(actual,indent=2,ensure_ascii=False)+'\n')
    else:
        assert actual == json.loads(fixture.read_text())
        print('Settings and KOReader parent bytes and write sequences passed',flush=True)
        # Use the firmware mapping and the Rust owner with instrumented panel and storage leaves.
        text = (src/'activities/settings/TextSettingsActivity.cpp').read_text()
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
