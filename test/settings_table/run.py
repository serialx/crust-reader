#!/usr/bin/env python3
"""Compare the golden settings lists with the pinned parent, for every board family.

golden.txt holds what the C++ table of the parent printed: for each row the
name, key, group, kind, choices, limits, field offset, flags and the effect of
each choice, for loading, saving, the settings screens and the web page. The
Rust table prints the same text in rust/crates/xp-ui/tests/settings_table.rs.
Board.cpp checks that src/SettingsBoard.cpp reports the facts of each board.
Web.cpp sends the same web requests to the parent and to the Rust table.
Lines that start with "=" or "+" carry a hash: "=" is a real board, "+" stands
for 64 combinations of the run-time facts.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command

PINNED = HERE / 'native_oracle'
# Build name, device flags, PSRAM. test_families() compares them with platformio.ini.
FAMILIES = {
    'default': (['X4', 'X3'], False),
    'sticky': (['STICKY'], False),
    'ws397': (['WS397'], True),
    'x4pro': (['X4PRO'], True),
    'metalio_eink4': (['METALIO_EINK4'], True),
    'x4c': (['X4CLASSIC'], True),
    'papermono': (['PAPERMONO'], True),
    'eego_a4': (['EEGO_A4'], True),
    'picco': (['PICCO'], True),
    'onepage': (['ONEPAGE'], False),
}
FULL = ['default', 'x4pro', 'metalio_eink4', 'eego_a4', 'picco']
FORWARD = ['HalClock.h', 'HalFrontlight.h', 'HalTiltSensor.h', 'HalGPIO.h', 'HalStorage.h', 'SdCardFontRegistry.h',
           'KOReaderCredentialStore.h', 'components/UITheme.h', 'util/DictionaryRegistry.h', 'activities/Activity.h',
           'I18n.h']


def test_families():
    """The flags above are those of platformio.ini, and no environment is missing."""
    found, name = {}, None
    for line in (ROOT / 'platformio.ini').read_text().splitlines():
        if line.startswith('['):
            name = line[5:-1] if line.startswith('[env:') else None
        elif name:
            row = found.setdefault(name, ([], []))
            row[0].extend(re.findall(r'^\s+-DFREEINK_DEVICE_(\w+)=1', line))
            if re.match(r'\s+-DBOARD_HAS_PSRAM\b', line):
                row[1].append(True)
            assert not re.search(r'FREEINK_CAP_(FRONTLIGHT|WARMLIGHT|HAPTIC|TOUCH)\b|CROSSPOINT_VECTOR_FONTS', line), line
    known = {tuple(sorted(devices)) for devices, _ in FAMILIES.values()}
    for name, (devices, psram) in found.items():
        if devices:
            assert tuple(sorted(devices)) in known, f'{name}: board family without golden lists'
    for name, (devices, psram) in FAMILIES.items():
        assert found[name] == (devices, [True] * psram), (name, found[name])


def pinned():
    manifest = json.loads((PINNED / 'manifest.json').read_text())
    texts = {}
    for row in manifest['files']:
        data = (PINNED / row['file']).read_bytes()
        assert hashlib.sha256(data).hexdigest() == row['sha256'], f"{row['file']} is not the pinned parent"
        texts[row['file'][:-4]] = data.decode()
    return texts


def between(text, start, end):
    assert text.count(start) >= 1 and end in text[text.index(start):], (start, end)
    return text[text.index(start):text.index(end, text.index(start))]


def prepare(build):
    include = build / 'include'
    texts = pinned()
    files = {name: '#pragma once\n#include "Stubs.h"\n' for name in FORWARD}
    files |= {name: '#pragma once\n#include "Device.h"\n'
              for name in ['Arduino.h', 'Wire.h', 'driver/gpio.h', 'esp_rom_sys.h']}
    files |= {
        'PersistableStore.h': '#pragma once\n#include <xp_settings.h>\n#include <mutex>\n'
                              '// The size of the device class, so that the fields get the offsets of the device.\n'
                              'template <typename T> class PersistableStore {\n  char state[5]{};\n public:\n'
                              '  static T& getInstance() { static T value; return value; }\n};\n',
        'SettingsList.h': texts['SettingsList.h'],
        'CrossPointSettings.h': texts['CrossPointSettings.h'],
        'HomeButtonSettings.h': texts['HomeButtonSettings.h'],
        'util/SlideSwitch.h': texts['SlideSwitch.h'],
        'activities/settings/SettingsActivity.h': texts['SettingsActivity.h'],
        'activities/settings/SettingsSection.h': texts['SettingsSection.h'],
        'xp_section.h': texts['xp_section.h'],
        'ActivityParts.inc': between(texts['SettingsActivity.cpp'], 'uint8_t categoryIdentity', 'void facts(')
                             + between(texts['SettingsActivity.cpp'], 'struct Schema {', '}  // namespace\n\nvoid'),
        'WebParts.inc': between(texts['WebPhysical.cpp'], 'void xp_web_setting(', 'void xp_web_relay_prepare('),
        'SettingsList.cpp': texts['SettingsList.cpp'],
        'ReaderFontSizes.cpp': texts['ReaderFontSizes.cpp'],
    }
    for name, text in files.items():
        path = include / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    # Every translation, so the numbers do not depend on what a build strips.
    subprocess.run([sys.executable, ROOT / 'scripts/gen_i18n.py', ROOT / 'lib/I18n/translations', include],
                   check=True, stdout=subprocess.DEVNULL)
    keys = between((include / 'I18nKeys.h').read_text(), 'enum class StrId', '};')
    (include / 'names.inc').write_text(''.join(f'"{key}",\n' for key in re.findall(r'^\s+(STR_\w+)', keys, re.M)))
    return include


def flags(include, family):
    devices, psram = FAMILIES[family]
    return ['-std=c++20', '-O1', '-w', '-DXP_SD_FONT_CATALOG', f'-I{include}', f'-I{HERE}',
            *(f'-DFREEINK_DEVICE_{device}=1' for device in devices), *(['-DBOARD_HAS_PSRAM'] if psram else []),
            *(f'-I{ROOT / path}' for path in ['src', 'lib', 'lib/EpdFont', 'lib/Epub',
              'lib/BlePageTurner/include', 'freeink-sdk/libs/network/BleKeyboardHost/include',
              'freeink-sdk/libs/hardware/BoardConfig/include', 'rust/crates/xp-ffi/include'])]


def live_board(include):
    """The current SettingsBoard.cpp, with the hardware of Stubs.h."""
    live = include.parent / 'live'
    (live / 'util').mkdir(parents=True, exist_ok=True)
    (live / 'CrossPointSettings.h').write_text((ROOT / 'src/CrossPointSettings.h').read_text())
    (live / 'util/PluginLocations.h').write_text(
        '#pragma once\n#include <xp_plugin.h>\n#include <vector>\nnamespace PluginLocations {\nstruct Entry {};\n'
        'inline void beginScan(void*, const char* const*, XpPluginLocationOps*) {}\n'
        'inline size_t finishScan(void*) { return 0; }\n}\n')
    settings = (ROOT / 'src/CrossPointSettings.cpp').read_text()
    facts = [re.search(rf'^\w+ CrossPointSettings::{name}\(\) {{.*?^}}\n', settings, re.M | re.S).group()
             for name in ['fadingFixSupported', 'hasPowerDoubleClick', 'defaultDoublePwrBtn']]
    (live / 'SettingsBoard.inc').write_text((ROOT / 'src/SettingsBoard.cpp').read_text() + ''.join(facts))
    return live


def golden(build):
    include = prepare(build)
    live = live_board(include)
    boards = [(build / f'board-{family}', subprocess.Popen(
        [*cxx_command(), f'-I{live}', *flags(include, family), str(HERE / 'Board.cpp'), '-o',
         str(build / f'board-{family}')])) for family in FAMILIES]
    jobs = []
    for family in FAMILIES:
        exe = build / f'oracle-{family}'
        jobs.append((family, exe, subprocess.Popen(
            [*cxx_command(), *flags(include, family), str(HERE / 'Oracle.cpp'), str(include / 'SettingsList.cpp'),
             str(include / 'ReaderFontSizes.cpp'), '-o', str(exe)])))
    for family, exe, job in jobs:
        assert job.wait() == 0, f'{family}: the pinned parent does not compile'
    with ThreadPoolExecutor(4) as pool:
        text = pool.map(lambda job: subprocess.run(
            [job[1], job[0], *(['full'] if job[0] in FULL else [])], check=True, capture_output=True, text=True).stdout, jobs)
    text = ''.join(text)
    expected = re.findall(r'^= (\S+ \w+) files=0', text, re.M)
    for (exe, job), family in zip(boards, FAMILIES):
        assert job.wait() == 0, f'{family}: SettingsBoard.cpp does not compile'
        for row in subprocess.run([exe, family], check=True, capture_output=True, text=True).stdout.splitlines():
            assert row == expected.pop(0), f'SettingsBoard.cpp: {row}'
    assert not expected
    return text


def web(build, archive):
    """The settings page: the pinned parent and the Rust table answer the same requests."""
    include = build / 'include'
    host = build / 'host.o'
    subprocess.run([*cxx_command(), '-std=c++20', '-O1', '-w', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_FAULT_INJECTION',
                    f"-I{ROOT / 'rust/crates/xp-ffi/include'}", '-c', str(ROOT / 'test/cmake/xp_ffi_host.cpp'),
                    '-o', str(host)], check=True)

    def run(family):
        exe = build / f'web-{family}'
        subprocess.run([*cxx_command(), *flags(include, family), str(HERE / 'Web.cpp'), str(include / 'SettingsList.cpp'),
                        str(include / 'ReaderFontSizes.cpp'), str(host), str(archive), '-o', str(exe)], check=True)
        done = subprocess.run([exe, family], capture_output=True, text=True)
        assert done.returncode == 0, f'{family}: {done.stdout}{done.stderr}'
        return done.stdout

    with ThreadPoolExecutor(4) as pool:
        print(''.join(pool.map(run, FAMILIES)), end='')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--archive', type=Path, help='host archive of xp-ffi, for the web page')
    parser.add_argument('--record', action='store_true')
    args = parser.parse_args()
    args.build.mkdir(parents=True, exist_ok=True)
    test_families()
    text = golden(args.build.resolve())
    path = HERE / 'golden.txt'
    if args.record:
        path.write_text(text)
    expected = path.read_text().splitlines()
    actual = text.splitlines()
    for number, (a, b) in enumerate(zip(expected, actual), 1):
        assert a == b, f'golden.txt:{number}\n  golden {a}\n  parent {b}'
    assert len(expected) == len(actual)
    print(f'{len(actual)} golden lines match the pinned parent for {len(FAMILIES)} board families')
    if args.archive:
        web(args.build.resolve(), args.archive.resolve())


if __name__ == '__main__':
    main()
