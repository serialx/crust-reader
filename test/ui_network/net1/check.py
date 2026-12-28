"""Compare the shipped functions with the frozen NET1 geometry and public-key text."""
from pathlib import Path
import os
import re
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.dont_write_bytecode = True
sys.path[:0] = [str(ROOT/'test'), str(ROOT/'test/reader_lifecycle')]
from theme_oracle import theme
from test_popup_resource import definition

UI = ROOT/'rust/crates/xp-ui/src'
APP = ROOT/'rust/crates/xp-ffi/src/app'
SDK = ROOT/'freeink-sdk/libs/ui/FreeInkUI'
FIELDS = """listRowHeight listRowGap listInset listSidePadding listScrollWidth listRowRadius
listSelectionStyle listScrollSide listTitleBold topPadding headerHeight tabBarHeight verticalSpacing
contentSidePadding popupFrameThickness popupCornerRadius batteryBarHeight headerSidePadding
buttonHintsHeight optionPopupInnerPadding optionPopupItemSpacing optionPopupDialogSideMargin
optionPopupSelectionVPadding""".split()


def metrics():
    yield 'struct Metrics { int ' + ','.join(FIELDS) + '; };'
    yield 'constexpr Metrics metrics[] = {'
    # Three Covers inherits the Lyra table except for its Home cover layout.
    three = theme('lyra/Lyra3CoversTheme.h')
    assert 'ThemeMetrics v = LyraMetrics::values;' in three
    assert all('v.' + field not in three for field in FIELDS)
    for name in ['BaseTheme', 'lyra/LyraTheme', 'lyra/LyraTheme', 'roundedraff/RoundedRaffTheme']:
        data = theme(name + '.h')
        values = [re.search(r'\.' + key + r'\s*=\s*(\w+)', data)[1] for key in FIELDS]
        yield '{' + ','.join(values) + '},'
    yield '};'


def libb64(work):
    # Host CI can run without PlatformIO. Keep the public-domain sources
    # from the pinned Arduino 3.3.11 package byte for byte in that case.
    core = Path(os.environ.get('PLATFORMIO_CORE_DIR', Path.home()/'.platformio'))
    packages = Path(os.environ.get('PLATFORMIO_PACKAGES_DIR', core/'packages'))
    installed = packages/'framework-arduinoespressif32/cores/esp32/libb64'
    sources = {name: (HERE/'libb64'/(name + '.txt')).read_bytes() for name in ('cencode.c', 'cencode.h')}
    if all((installed/name).is_file() and (installed/name).read_bytes() == data for name, data in sources.items()):
        return installed
    for name, data in sources.items():
        (work/name).write_bytes(data)
    return work


def run(work, archive):
    (work/'metrics.inc').write_text('\n'.join(metrics()))
    # The SDK returns no key on test builds. Exercise the code after the
    # compile-time guard without installing or defining a release key.
    legacy = (HERE/'encode.inc').read_text()
    guard = 'if constexpr (sizeof(RELEASE_KEY) == 1) return 0;'
    (work/'post_guard.inc').write_text(legacy.replace(guard, '').strip().removesuffix(';'))
    codec = libb64(work)
    print('Compiling', codec/'cencode.c', flush=True)
    sp.run(['cc', '-c', codec/'cencode.c', '-o', work/'cencode.o'], check=True)
    sp.run(['c++', '-std=c++20', '-O1', '-DFREEINK_UI_COMPONENT_STYLE=0', '-I', work,
            '-I', codec, '-I', SDK/'include', '-I', ROOT/'rust/crates/xp-ffi/include', HERE/'Oracle.cpp',
            SDK/'src/FreeInkUI.cpp', work/'cencode.o', '-o', work/'oracle'], check=True)
    lines = sp.check_output([work/'oracle']).split(b'\n')
    expected = lines[:259]
    assert all(re.fullmatch(rb'[A-Za-z0-9+/]{43}=', text) for text in expected)
    assert expected[-1].startswith(b'+/')
    records = b'\n'.join(lines[259:])
    paint = (APP/'catalog/shell/paint.rs').read_text()
    wifi = definition((UI/'network/wifi_view.rs').read_text(), 'fn apply_theme(')
    wifi = wifi.replace('&mut self', 'layout: &mut wifi_view::Layout', 1).replace('self.', 'layout.')
    wifi = wifi.replace('crate::theme::', 'xp_ui::theme::').replace('super::style_list', 'xp_ui::network::style_list')
    encode = definition((APP/'catalog/opds/acquire.rs').read_text(), 'fn public_key_text')
    # The production function must compile with neither std nor alloc.
    (work/'fixed.rs').write_text('#![no_std]\n#![forbid(unsafe_code)]\npub ' + encode)
    sp.run(['rustc', '--edition=2021', '--crate-type=lib', '--out-dir', work, work/'fixed.rs'], check=True)
    host = (APP/'wifi.rs').read_text()
    manual = definition((APP.parent/'settings/actions.rs').read_text(), 'fn sync_clock(')
    automatic = (UI/'network/wifi_owner/effects.rs').read_text()
    start = 'if (p.clock_available)'
    end = '(p.trusted_time_start)();'
    automatic = automatic[automatic.index(start):automatic.index(end) + len(end)]
    calls = '\n'.join([definition(host, 'fn clock_synced('), definition(host, 'fn mark_clock_synced('),
                       manual.replace('let clock = unsafe { &wifi::XP_WIFI_PHYSICAL };', '')
                             .replace('unsafe { (clock.clock_sync)() != 0 }', 'attempt()')
                             .replace('crate::settings::table::live()', 'live()'),
                       'fn automatic(available: bool) {',
                       automatic.replace('(p.clock_available)() != 0', 'available')
                                .replace('(p.clock_sync)() != 0', 'attempt()')
                                .replace('(p.trusted_time_start)();', "event('T');")
                                .replace('H::', '').replace('save_settings()', 'save()'), '}'])
    (work/'candidate.rs').write_text('\n'.join([definition(paint, 'fn search_button('),
                                            definition(paint, 'fn content('), wifi, encode, calls]))
    (work/'check.rs').write_bytes((HERE/'check.rs').read_bytes())
    deps = archive.parent/'deps'
    lib = max(deps.glob('libxp_ui-*.rlib'), key=lambda f: f.stat().st_mtime_ns)
    sp.run(['rustc', '--edition=2021', '-Cpanic=abort', '-Clto=yes', '-Copt-level=1', '-L', 'dependency='+str(deps),
            '--extern', 'xp_ui='+str(lib),
            '--extern', 'crust_app='+str(max(deps.glob('libcrust_app-*.rlib'), key=lambda f: f.stat().st_mtime_ns)),
            work/'check.rs', '-o', work/'check'], check=True)
    result = sp.check_output([work/'check'], input=records)
    assert result == b'\n'.join(expected) + b'\n'
    # Shift a hit, a Wi-Fi row, a touch row and a popup padding independently.
    for prefix, index in [(b'hit ', 8), (b'wifi ', 5), (b'catalog 0 528 792 1 ', 6), (b'catalog ', 22)]:
        row = next(line for line in records.splitlines() if line.startswith(prefix))
        fields = row.split()
        fields[index] = str(int(fields[index])+1).encode()
        fault = records.replace(row, b' '.join(fields), 1)
        assert sp.run([work/'check'], input=fault, capture_output=True).returncode != 0
    fault = records.replace(b'AS1T', b'ATS1')
    assert sp.run([work/'check'], input=fault, capture_output=True).returncode != 0
    print('259 libb64 encodings, 16 sync traces, 1152 rectangles, 64 Wi-Fi layouts, '
          '320 catalog layouts, five faults rejected')



if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp), Path(sys.argv[1]))
