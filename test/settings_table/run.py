#!/usr/bin/env python3
"""Compile the live board probes and replay the recorded web contract."""
import argparse
import hashlib
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command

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
WEB = {
    'default': (7069368, 'a8603397b260c91afcc964211844e053b427c90e620ebcc8e8644eb4bf83c298'),
    'sticky': (3471661, 'af6e891ad0bdc13cfb7b087b69eb269fee6c38c0a825769783121693ec0a7844'),
    'ws397': (3572782, 'f854a9f64b4dba63cb9a4a5a6591be7f9939e1b61c4e794e074c5cb7764779f2'),
    'x4pro': (4190961, '0a0be291a6abd19dcc22dbe182dd00ca3377fe47653f9fb31cb6fd28e65c822d'),
    'metalio_eink4': (3830715, '41558854faf15f204ceda0c26049fad32bfd74669917d2b4ba4cadc7983d06bd'),
    'x4c': (3572780, '0b1209eb002f020fe990ab622a1d2af59dd9ea528614725f47a4b06267bfb79d'),
    'papermono': (3811009, '1598a95b85d59c8aa9c1505774d8650a60a169b65187fc3d194b3ecd78481fa7'),
    'eego_a4': (4201821, '027dc6b6e584da9d461e31f943fc83ec85efe03abc819c2dff0de8fc9b554607'),
    'picco': (4033781, 'e39b45e1154a68fe32c9b5f988dbd148f55b26a4e4623779c4ce1e81102af489'),
    'onepage': (3532966, '742f2195cd3510dde68d46ee6db86e0deb898456857784fd6278d293fa2f0fae'),
}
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


def between(text, start, end):
    assert text.count(start) >= 1 and end in text[text.index(start):], (start, end)
    return text[text.index(start):text.index(end, text.index(start))]


def prepare(build):
    include = build / 'include'
    files = {name: '#pragma once\n#include "Stubs.h"\n' for name in FORWARD}
    files |= {name: '#pragma once\n#include "Device.h"\n'
              for name in ['Arduino.h', 'Wire.h', 'driver/gpio.h', 'esp_rom_sys.h']}
    files |= {
        'PersistableStore.h': '#pragma once\n#include <xp_settings.h>\n#include <mutex>\n'
                              '// The size of the device class, so that the fields get the offsets of the device.\n'
                              'template <typename T> class PersistableStore {\n  char state[5]{};\n public:\n'
                              '  static T& getInstance() { static T value; return value; }\n};\n',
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
    source = (ROOT / 'src/SettingsBoard.cpp').read_text()
    # The web fixture supplies its own synthetic directory entries.
    head = source[:source.index('namespace {\nstruct Folders')]
    (live / 'SettingsBoard.inc').write_text(head + ''.join(facts))
    return live


def boards(build):
    include = prepare(build)
    live = live_board(include)
    text = (HERE / 'golden.txt').read_text()
    expected = re.findall(r'^= (\S+ \w+) files=0', text, re.M)
    for family in FAMILIES:
        exe = build / f'board-{family}'
        subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', *cxx_command(), f'-I{live}', *flags(include, family), str(HERE / 'Board.cpp'),
                        '-o', exe], check=True)
        for row in subprocess.check_output([exe, family], text=True).splitlines():
            assert row == expected.pop(0), f'SettingsBoard.cpp: {row}'
    assert not expected


def web(build, archive):
    """Every POST and GET contributes its ordered response, effects and 704 bytes."""
    include = build / 'include'
    host = build / 'host.o'
    subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', *cxx_command(), '-std=c++20', '-O1', '-w', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_FAULT_INJECTION',
                    f"-I{ROOT / 'rust/crates/xp-ffi/include'}", '-c', str(ROOT / 'test/cmake/xp_ffi_host.cpp'),
                    '-o', str(host)], check=True)

    def run(family):
        exe = build / f'web-{family}'
        subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', *cxx_command(), f"-I{build / 'live'}", *flags(include, family), str(HERE / 'Web.cpp'),
                        str(host), str(archive), '-o', str(exe)], check=True)
        index, *pages = (HERE / 'post-bounds.txt').read_text().strip().split('\n\n')
        scenarios = {name: keys for name, *keys in map(str.split, index.splitlines())}
        inputs = []
        for key in scenarios[family]:
            rows = pages[int(key)].splitlines()
            inputs.extend([str(len(rows)), *rows])
        output = subprocess.check_output([exe, family], input='\n'.join(inputs).encode())
        print(f'{family}: {len(output)} bytes')
        actual = hashlib.sha256(output).hexdigest()
        assert (len(output), actual) == WEB[family], f'{family} web trace changed: {actual}'
        print(output[output.rindex(f'{family}: '.encode()):].decode().strip())

    for family in FAMILIES:
        run(family)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--archive', type=Path, help='host archive of xp-ffi, for the web page')
    args = parser.parse_args()
    args.build.mkdir(parents=True, exist_ok=True)
    test_families()
    boards(args.build.resolve())
    if args.archive:
        web(args.build.resolve(), args.archive.resolve())


if __name__ == '__main__':
    main()
