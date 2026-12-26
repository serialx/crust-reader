"""Run the frozen canvas and production Rust with the same native storage."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
NATIVE = ROOT / 'src/activities/settings'
APP = ROOT / 'rust/crates/xp-ffi/src/app/updates'
sys.path.insert(0, str(ROOT / 'test/reader_lifecycle'))
from extract import definition


def between(text, start, end):
    return text[text.index(start):text.index(end, text.index(start))]


def native(old):
    base = HERE / 'legacy' if old else NATIVE
    header = (base / 'UpdateCanvas.h').read_text()
    body = (base / ('UpdateCanvas.cpp' if old else 'UpdateResources.cpp')).read_text()
    code = header[header.index('struct UpdateCanvas {'):]
    code += between(body, 'UpdateCanvas::UpdateCanvas(', 'void UpdateCanvas::forget(')
    code += definition(body, 'void UpdateCanvas::forget(')
    if old:
        code += definition(body, 'const char* UpdateCanvas::text(')
        code += between(body, 'MappedInputManager::Labels UpdateCanvas::hintLabels', '#if !FREEINK_BAND_ONLY')
        code += between(body, 'bool UpdateCanvas::showDownloadAllRow', '// Standard CRC')
        code += between(body, 'void UpdateCanvas::rebuildRowItems', 'void UpdateCanvas::setFamilyStatus')
        code += 'XpUiPaint UpdateCanvas::rustResources() {return {};}'
        code += definition(body, 'static bool drawProgressWindow(')
        code += definition(body, 'uint8_t xp_update_buffered(')
    else:
        code += definition(body, 'bool UpdateCanvas::row(')
        code += between(body, 'struct UpdateList {', 'UpdateCanvas* xp_update_canvas(')
        code += definition(body, 'uint8_t xp_update_row(') + '}'
    return code


def run(work, archive):
    deps = archive.parent / 'deps'
    family = definition((APP / 'manifest.rs').read_text(), 'pub(super) struct Family')
    (work / 'probe.rs').write_text('''
use core::{ffi::{c_char,c_void},mem::MaybeUninit,ptr};
use xp_ui::updates::{state::*,Feedback};
type Raw=*mut c_void;
struct Screen { canvas: Raw }
impl Screen {fn lock(&self) {}}
mod manifest { #[repr(C)] ''' + family + ''' }
#[path="''' + str(APP / 'canvas.rs') + '''"] mod canvas;
#[path="''' + str(APP / 'resources.rs') + '''"] mod resources;
#[no_mangle]
unsafe extern "C" fn prepare(c:Raw,s:&State,group:i32){
    let canvas=resources::Canvas::locked(c);
    canvas.filter(group);
    canvas.prepare(s)
}
#[no_mangle]
unsafe extern "C" fn buffered(c:Raw,s:&State,scene:&mut xp_ui::ffi::SceneView,next:*mut Feedback)->u8 {
    resources::buffered(c,s,scene,next)
}
#[no_mangle]
unsafe extern "C" fn region(c:Raw,bar:&xp_ui::scene::Command,line:i32)->xp_ui::scene::Rect {
    resources::Canvas::locked(c).progress(core::slice::from_ref(bar),line,false)
}
''')
    lib = work / 'libprobe.a'
    subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Cpanic=abort', '-Clto=thin', '-Copt-level=1',
                    '-Ldependency=' + str(deps), '--extern', 'xp_ui=' + str(next(deps.glob('libxp_ui-*.rlib'))),
                    work/'probe.rs', '-o', lib], cwd=ROOT/'rust', check=True)
    fixture = (HERE / 'canvas_fixture.cpp').read_text()
    source = fixture.replace('// FROZEN', native(True)).replace('// CURRENT', native(False))
    (work / 'probe.cpp').write_text(source)
    exe = work / 'compare'
    subprocess.run(['c++', '-std=c++20', '-I'+str(ROOT/'rust/crates/xp-ffi/include'),
                    work/'probe.cpp', lib, '-o', exe], check=True)
    subprocess.run([exe], check=True)
    for fault in ('label', 'height'):
        assert subprocess.run([exe, fault]).returncode == 1


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory), Path(sys.argv[1]).resolve())
