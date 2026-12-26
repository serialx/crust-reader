"""Compare live network layouts with the J5H callbacks and frozen NET1 search."""
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE.parent))
from net1.check import APP, ROOT, SDK, FIELDS, definition, metrics


def candidate(work):
    src = ROOT / 'src/activities'
    cat = (src / 'CatalogPhysical.cpp').read_text()
    wifi = (src / 'network/WifiSelectionPhysical.cpp').read_text()
    table = cat[cat.index('[](XpUiCatalogLayout* layout,'):cat.index('[](uint8_t query)')]
    tokens, offset, _ = table.split(',\n')
    live = '\n'.join([
        definition(cat, 'uint8_t fillLayout('),
        'struct WifiPhysical { static void screenFacts(void*, XpUiWifiLayout*); };',
        definition(wifi, 'void WifiPhysical::screenFacts('),
        'auto tokens = ' + tokens + ';',
        'auto offset = ' + offset + ';',
    ])
    (work / 'candidate.inc').write_text(live + """
extern "C" uint8_t sampleNative(XpUiCatalogLayout* c, XpUiWifiLayout* w,
                                 uint8_t page, bool notice, int16_t line, int16_t* minimum, int16_t* shift) {
  WifiPhysical::screenFacts(nullptr,w);
  const auto kind = fillLayout(c,page,notice);
  tokens(c,line);
  *minimum = refreshSharedUiThemeTokens(line).minTouchSize;
  *shift = offset();
  return kind;
}
""")
    return """
extern "C" {
    fn sampleNative(c: &mut Layout, w: &mut wifi_view::Layout, page: u8, notice: bool,
                    line: i16, minimum: &mut i16, shift: &mut i16) -> u8;
}
fn sample(c: &mut Layout,w: &mut wifi_view::Layout,page: u8,notice: bool,line: i16)->(u8,i16,i16){
    let (mut minimum,mut shift)=(0,0);
    // SAFETY: The same exclusive layout loans as the frozen pair.
    let kind=unsafe {sampleNative(c,w,page,notice,line,&mut minimum,&mut shift)};
    (kind,minimum,shift)
}
"""


def run(work, archive):
    FIELDS.append('controlRadius')
    (work / 'metrics.inc').write_text('\n'.join(metrics()))
    paint = (APP / 'catalog/shell/paint.rs').read_text()
    (work / 'candidate.rs').write_text('\n'.join([
        definition(paint, 'fn search_button('), definition(paint, 'fn content('), candidate(work),
    ]))
    (work / "check.rs").write_bytes((HERE / "check.rs").read_bytes())
    deps = archive.parent / 'deps'
    ui = max(deps.glob('libxp_ui-*.rlib'), key=lambda f: f.stat().st_mtime_ns)
    includes = ['-I', work, '-I', ROOT / 'src', '-I', ROOT / 'rust/crates/xp-ffi/include', '-I', SDK / 'include']
    cxx = ['c++', '-std=c++20', '-O1', '-DFREEINK_UI_COMPONENT_STYLE=0', *includes, '-c']
    sp.run([*cxx, SDK / 'src/FreeInkUI.cpp', '-o', work / 'ui.o'], check=True)
    for flags in [[], ['-DOMIT_FONTS']]:
        sp.run([*cxx, *flags, HERE / 'oracle.cpp', '-o', work / 'oracle.o'], check=True)
        sp.run(['rustc', '--edition=2021', '-Cpanic=abort', '-Clto', '-Copt-level=1',
                '-L', f'dependency={deps}', '--extern', f'xp_ui={ui}', '-C', 'link-arg=oracle.o',
                '-C', 'link-arg=ui.o', '-l', 'c++' if sys.platform == 'darwin' else 'stdc++',
                work / "check.rs", "-o", work / 'check'], cwd=work, check=True)
        sp.run([work / 'check'], check=True)
        for fault in ['rectangle', 'theme', 'offset']:
            result = sp.run([work / 'check', fault], cwd=work, capture_output=True)
            assert result.returncode != 0 and b'assertion' in result.stderr, fault
        print(flags or 'full fonts', '3840 pairs, swapped rectangle, stale theme and shifted offset rejected')


with tempfile.TemporaryDirectory() as directory:
    run(Path(directory), Path(sys.argv[1]).resolve())
