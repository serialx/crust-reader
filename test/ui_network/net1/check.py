"""Compare the shipped functions with the frozen NET1 geometry and public-key text."""
from pathlib import Path
import base64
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
contentSidePadding popupFrameThickness popupCornerRadius batteryBarHeight""".split()


def metrics():
    yield 'struct Metrics { int ' + ','.join(FIELDS) + '; };'
    yield 'constexpr Metrics metrics[] = {'
    for name in ['BaseTheme', 'lyra/LyraTheme', 'lyra/LyraTheme', 'roundedraff/RoundedRaffTheme']:
        data = theme(name + '.h')
        values = [re.search(r'\.' + key + r'\s*=\s*(\w+)', data)[1] for key in FIELDS]
        yield '{' + ','.join(values) + '},'
    yield '};'


def run(work, archive):
    (work/'metrics.inc').write_text('\n'.join(metrics()))
    # The SDK returns no key on test builds. Exercise the code after the
    # compile-time guard without installing or defining a release key.
    legacy = (HERE/'encode.inc').read_text()
    guard = 'if constexpr (sizeof(RELEASE_KEY) == 1) return 0;'
    (work/'post_guard.inc').write_text(legacy.replace(guard, '').strip().removesuffix(';'))
    sp.run(['c++', '-std=c++20', '-O1', '-DFREEINK_UI_COMPONENT_STYLE=0', '-I', work,
            '-I', SDK/'include', '-I', ROOT/'rust/crates/xp-ffi/include', HERE/'Oracle.cpp',
            SDK/'src/FreeInkUI.cpp', '-o', work/'oracle'], check=True)
    vectors = [base64.b64encode(bytes((seed+i) % 256 for i in range(32))) for seed in range(256)]
    lines = sp.check_output([work/'oracle'], input=b'\n'.join(vectors)+b'\n').splitlines()
    expected = lines[:256]
    assert expected == vectors
    clocks, geometry = lines[256:272], lines[272:]
    records = b'\n'.join(clocks+geometry) + b'\n'
    paint = (APP/'catalog/shell/paint.rs').read_text()
    wifi = definition((UI/'network/wifi_view.rs').read_text(), 'fn apply_theme(')
    wifi = wifi.replace('&mut self', 'layout: &mut wifi_view::Layout', 1).replace('self.', 'layout.')
    wifi = wifi.replace('crate::theme::', 'xp_ui::theme::').replace('super::style_list', 'xp_ui::network::style_list')
    encode = definition((APP/'catalog/opds/acquire.rs').read_text(), 'fn public_key_text')
    assert encode.count('.try_reserve_exact(') == 2
    encode = encode.replace('.try_reserve_exact(', '.reserve_under_test(')
    host = (APP/'wifi.rs').read_text()
    manual = definition((APP.parent/'settings/actions.rs').read_text(), 'fn sync_clock(')
    automatic = (UI/'network/wifi_owner/effects.rs').read_text()
    start = 'if (p.clock_available)'
    end = '(p.trusted_time_start)();'
    automatic = automatic[automatic.index(start):automatic.index(end) + len(end)]
    calls = '\n'.join([definition(host, 'fn clock_synced('), definition(host, 'fn mark_clock_synced('),
                       manual.replace('let clock = unsafe { &wifi::XP_WIFI_PHYSICAL };', '')
                             .replace('unsafe { (clock.clock_sync)() != 0 }', 'attempt()')
                             .replace('crate::settings::table::record()', 'record()'),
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
            '--extern', 'xp_ui='+str(lib), work/'check.rs', '-o', work/'check'], check=True)
    result = sp.check_output([work/'check'], input=records).splitlines()
    assert result == expected
    for index in [7, 11]:
        fields = geometry[0].split()
        fields[index] = str(int(fields[index])+1).encode()
        fault = b'\n'.join(clocks + [b' '.join(fields)] + geometry[1:])
        assert sp.run([work/'check'], input=fault, capture_output=True).returncode != 0
    fault = records.replace(b'AS1T', b'ATS1')
    assert sp.run([work/'check'], input=fault, capture_output=True).returncode != 0
    print('16 sync traces, 1152 frozen rectangles and Wi-Fi layouts, 256 generated encodings, two allocation refusals, three faults rejected')


with tempfile.TemporaryDirectory() as tmp:
    run(Path(tmp), Path(sys.argv[1]))
