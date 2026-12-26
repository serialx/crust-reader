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
    cat = (ROOT / 'src/activities/CatalogPhysical.cpp').read_text()
    leaf = (ROOT / 'src/components/UIThemeTokens.cpp').read_text()
    offset = cat.split('[]() -> int16_t { return ', 1)[1].split('; }', 1)[0]
    (work / 'candidate.inc').write_text('\n'.join([
        '#include <xp_catalog_physical.h>', '#include <xp_theme_tokens.h>',
        definition(cat, 'extern "C" XpNetworkScreen xp_native_network_screen('),
        definition(leaf, 'extern "C" XpThemeTokens xp_native_theme_tokens('),
        'extern "C" int16_t offset() { return ' + offset + '; }',
    ]))
    return f"""
#[path = "{APP / 'theme_tokens.rs'}"]
mod theme_tokens;
#[path = "{APP / 'network_layout.rs'}"]
mod network_layout;
extern "C" {{
    fn offset() -> i16;
}}
fn sample(c: &mut Layout, w: &mut wifi_view::Layout, page: u8, notice: bool, line: i16) -> (u8, i16, i16) {{
    network_layout::wifi(w);
    let kind = network_layout::catalog(c, page, notice);
    network_layout::controls(c, line);
    let minimum = theme_tokens::refresh(line).min_touch_size;
    // SAFETY: The fixture has already selected this board.
    (kind, minimum, unsafe {{ offset() }})
}}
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
