"""Run the frozen canvas and production Rust with the same native storage."""

from pathlib import Path
import subprocess
import sys
import tempfile
import os
from canvas_owner import owner

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
NATIVE = ROOT / 'src/activities/settings'
APP = ROOT / 'rust/crates/xp-ffi/src/app/updates'
sys.path.insert(0, str(ROOT / 'test/reader_lifecycle'))
from extract import definition


def between(text, start, end):
    return text[text.index(start) : text.index(end, text.index(start))]


def native(old):
    base = HERE / 'legacy' if old else NATIVE
    header = (base / 'UpdateCanvas.h').read_text()
    body = (base / 'UpdateCanvas.cpp').read_text()
    code = header[header.index('struct UpdateCanvas {') :]
    code += between(body, 'UpdateCanvas::UpdateCanvas(', 'void UpdateCanvas::forget(')
    if not old:
        code += definition(body, 'struct UpdateLoan {').split('  XpUiPaint resources()')[0]
        code += 'XpUiPaint resources(){return {};} };'
        code += definition(body, 'static bool drawProgressWindow(')
        return (
            code
            + 'extern "C" {'
            + definition(body, 'UpdateProgress xp_update_progress(')
            + definition(body, 'UpdateProgress xp_update_region(')
            + definition(body, 'uint8_t xp_update_buffered(')
            + '}'
        )
    code += definition(body, 'void UpdateCanvas::forget(')
    code += definition(body, 'const char* UpdateCanvas::text(')
    code += between(body, 'MappedInputManager::Labels UpdateCanvas::hintLabels', '#if !FREEINK_BAND_ONLY')
    code += between(body, 'bool UpdateCanvas::showDownloadAllRow', '// Standard CRC')
    code += between(body, 'void UpdateCanvas::rebuildRowItems', 'void UpdateCanvas::setFamilyStatus')
    code += 'XpUiPaint UpdateCanvas::rustResources() {return {};}'
    code += definition(body, 'static bool drawProgressWindow(')
    code += definition(body, 'XpUiRect xp_update_progress(')
    code += definition(body, 'uint8_t xp_update_buffered(')
    return code


def run(work, archive):
    deps = archive.parent / 'deps'
    replay = (APP / 'replay.rs').read_text()
    progress = definition(replay, 'fn log_progress(')
    window = between(replay, 'if kind == CACHE {', ';\n    if region.h')
    bar = definition((APP / 'paint.rs').read_text(), 'fn bar(')
    (work / 'probe.rs').write_text(
        owner()
        + bar
        + (HERE / 'canvas_probe.rs').read_text()
        + '''
use xp_ui::{updates::Feedback, scene::Rect, ffi::SceneView};
use xp_ui::scene::Command;
const PROGRESS: u32 = 0x8000_0003;
'''
        + progress
        + '''
type Raw = *mut core::ffi::c_void;
#[path="'''
        + str(APP / 'progress.rs')
        + '''"] mod progress;
extern "C" {
    fn capture(data: *const u8, size: usize);
    fn xp_update_region(kind: u8, bar:*const Rect) -> progress::Metrics;
    fn xp_update_progress(kind: u8, bar:*const Rect, line: i32) -> progress::Metrics;
    fn xp_update_buffered(c: Raw, scene: &SceneView, region: Rect, labels:*const *const c_char,rows:*const xp_ui::settings::settings_ffi::DataRow,n:usize) -> u8;
}
#[no_mangle]
unsafe extern "C" fn buffered(c:Raw,s:&State,scene:&mut SceneView,next:*mut Feedback,measured:&mut Rect)->u8 {
    match progress::buffered(s,scene,&mut (*next).last_percent,|view| xp_update_region(s.kind, bar(std::slice::from_raw_parts(view.commands,view.command_count.into())))) {
        Some(rect) => { *measured=rect; xp_update_buffered(c,scene,rect,ptr::null(),ptr::null(),0) },
        None => 2,
    }
}
#[no_mangle]
unsafe extern "C" fn region(kind:u8,scene:&SceneView,band:bool)->Rect { let p=bar(std::slice::from_raw_parts(scene.commands,scene.command_count.into()));
    if band {
        log_progress(core::slice::from_raw_parts(scene.commands,scene.command_count.into()), |text| {
            let message = text.to_string();
            capture(message.as_ptr(), message.len());
        });
        let commands = core::slice::from_raw_parts(scene.commands, scene.command_count.into());
        let line = 21;
        '''
        + window
        + '''
    } else { xp_update_region(kind,p).region() }
}
'''
    )
    lib = work / 'libprobe.a'
    subprocess.run(
        [
            'rustc',
            '--edition=2021',
            '--crate-type=staticlib',
            '-Cpanic=abort',
            '-Clto=thin',
            '-Copt-level=1',
            '-Ldependency=' + str(deps),
            '--extern',
            'xp_ui=' + str(next(deps.glob('libxp_ui-*.rlib'))),
            work / 'probe.rs',
            '-o',
            lib,
        ],
        cwd=ROOT / 'rust',
        env=dict(os.environ, RUSTC_BOOTSTRAP='1'),
        check=True,
    )
    fixture = (HERE / 'canvas_fixture.cpp').read_text()
    source = fixture.replace('// FROZEN', native(True)).replace('// CURRENT', native(False))
    (work / 'probe.cpp').write_text(source)
    exe = work / 'compare'
    for a4 in (0, 1):
        subprocess.run(
            [
                'c++',
                '-std=c++20',
                f'-DFREEINK_DEVICE_EEGO_A4={a4}',
                '-I' + str(ROOT / 'rust/crates/xp-ffi/include'),
                work / 'probe.cpp',
                lib,
                '-o',
                exe,
            ],
            check=True,
        )
        subprocess.run([exe], check=True)
        for fault in ('label', 'height', 'progress'):
            if subprocess.run([exe, fault]).returncode != 1:
                raise SystemExit(f'Canvas comparison missed {fault} fault')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory), Path(sys.argv[1]).resolve())
