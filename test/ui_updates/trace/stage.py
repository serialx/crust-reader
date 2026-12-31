"""Build the shipping update driver and its native canvas into one host process."""

from pathlib import Path
import shutil
import os
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
APP = ROOT / 'rust/crates/xp-ffi/src/app'
UPDATES = APP / 'updates'
NATIVE = ROOT / 'src/activities/settings'
sys.path.insert(0, str(ROOT / 'test/reader_lifecycle'))
from extract import definition


def replace(text, key, value):
    if text.count(key) != 1:
        raise ValueError(f'expected one site for {key!r}')
    return text.replace(key, value)


def between(text, first, last):
    start = text.index(first)
    return text[start : text.index(last, start)]


def canvas():
    header = (NATIVE / 'UpdateCanvas.h').read_text()
    body = (NATIVE / 'UpdateCanvas.cpp').read_text()
    # The renderer double keeps source identity separate from its owner. A host
    # footer contains four 64-bit pointers, so align the same 18-word bank.
    src = header[header.index('struct UpdateCanvas {') :]
    src = replace(src, 'uint32_t record[18]', 'alignas(void*) uint32_t record[18]')
    src += between(body, 'UpdateCanvas::UpdateCanvas(', '// Standard CRC')
    src = replace(src, 'source->owner', 'renderer.owner')
    src += body[body.index('extern "C" {') :]
    src = (
        src[: src.index('  XpUiPaint resources()')]
        + '  XpUiPaint resources(){return {&canvas};} };\n'
        + src[src.index('static bool drawProgressWindow') :]
    )
    src = replace(src, 'auto replacement =', 'Tag tag("commands"); auto replacement =')
    src = replace(
        src,
        'if (!c->reserve(n)) return false;',
        '''
        event("reserve %u %u",n,c->capacity);
        const auto id=block(c->commands.get());
        const bool ok=c->reserve(n);
        event("bank %u %u %u %u",ok,c->capacity,id,block(c->commands.get()));
        if(!ok) return false;''',
    )
    for key, hook in [
        ('void xp_update_detach(UpdateCanvas* c) {', 'event("detach");'),
        ('void xp_update_release(UpdateCanvas* c, bool final) {', 'if(!final) event("release");'),
        (
            'void* record = c->completed.record;',
            'event("loan %d %d",replay,c->renderer.presentationSource()==record);',
        ),
    ]:
        src = replace(src, key, key + '\n' + hook)
    return src


def driver(work):
    def read(file):
        return (UPDATES / f'{file}.rs').read_text()

    for name in ('driver.rs', 'panel.rs', 'services.rs', 'observe.rs'):
        shutil.copyfile(HERE / name, work / name)
    app = (APP / 'mod.rs').read_text()
    (work / 'locks.rs').write_text(
        between(app, 'struct RenderGuard {', 'fn request_update()')
        + 'impl App {'
        + definition(app, 'fn render_lock(&self)').replace('Self::RenderGuard', 'RenderGuard')
        + '}'
    )
    manifest = read('manifest')
    for statement, event in [
        ('data.groups[k] = intern(self.field(g, b"label")?)?;', 'mark!(c"fill-group", k, data.groups[k], 0);'),
        ('File { name, size, crc }.store(&mut data.files, at);', 'mark!(c"fill-file", name, size, crc);'),
        (
            'data.families[families_seen] = f;',
            'mark!(c"fill-family", f.name, f.description, f.mask); mark!(c"range", f.start, f.count, f.total);',
        ),
    ]:
        manifest = replace(manifest, statement, statement + event)
    (work / 'manifest.rs').write_text(manifest)
    for name, file in [
        ('sync', APP / 'sync.rs'),
        ('stable_owner', APP / 'stable_owner.rs'),
        ('labels', UPDATES / 'labels.rs'),
        ('json', APP.parent / 'json.rs'),
        ('json_value', APP.parent / 'json_value.rs'),
        ('model', UPDATES / 'model.rs'),
        ('manifest', work / 'manifest.rs'),
    ]:
        with (work / 'driver.rs').open('a') as out:
            print(f'#[path="{file}"] mod {name};', file=out)
    text = (APP / 'resources.rs').read_text()
    (work / 'text.rs').write_text(
        between(text, '#[derive(Default)]', '    pub fn copy(')
        + definition(text, 'pub fn copy(')
        + definition(text, 'pub fn assign(')
        + definition(text, 'pub fn assign_parts(')
        + definition(text, 'pub fn bytes(')
        + '}'
    )
    mod = read('mod')
    parts = [
        between(mod, 'extern "C" {', 'pub(super) struct Screen'),
        definition(mod, 'fn name(kind:'),
        definition(mod, 'fn make('),
        definition(mod, 'impl Drop for Screen'),
        'impl Screen {',
    ]
    for method in ('lock', 'error', 'set_error', 'exit'):
        parts.append(definition(mod, f'fn {method}('))
    for method in ('event', 'begin', 'joined', 'progress', 'install', 'picked', 'confirmed', 'action'):
        parts.append(definition(read('flow'), f'fn {method}('))
    parts.append('}')
    fonts = read('fonts')
    parts += [between(fonts, 'use manifest::', 'use xp_ui::'), definition(fonts, 'extern "C"'), 'impl Screen {']
    for method in (
        'fn pump',  # All callback leaves including the fake clock are safe here.
        'fn fail',
        'fn load_fonts',
        'unsafe fn fetch',
        'fn catalogue',
        'fn change',
        'fn clear_rows',
        'fn filter',
        'fn status',
        'fn family',
        'fn activate',
        'fn delete',
        'fn download',
        'fn retry',
    ):
        parts.append(definition(fonts, method + '('))
    parts.append('}')
    jobs = read('jobs')
    parts += [
        between(jobs, 'struct Probe', 'impl Screen'),
        'impl Screen {',
        definition(jobs, 'fn clear_cache('),
        '}',
    ]
    owner = '\n'.join(parts)
    owner = owner.replace('app.runtime.now_ms', '|| CLOCK.get()')
    owner = owner.replace('fn clear_rows(&self) {', 'fn clear_rows(&self) { println!("clear");')
    owner = owner.replace(
        'data.view.dirty = true;\n        })', 'data.view.dirty = true;}); println!("filter {}",group);'
    )
    owner = owner.replace(
        '(*data).view.dirty = true;',
        '(*data).view.dirty = true;drop(_guard); println!("status {} {}",index,installed as u8);',
    )
    owner = owner.replace(
        '(*data).view.reserve_rows(&(*data).catalogue);',
        'catalogue(self.canvas); (*data).view.reserve_rows(&(*data).catalogue); row_banks(self.canvas);',
    )
    for name in ('bank', 'buffers', 'content', 'catalogue'):
        code = read(name).replace('#![forbid(unsafe_code)]', '')
        if name == 'bank':
            code = code.replace('malloc(bytes)', 'crate::request(bytes)').replace(
                'free(p.as_ptr().cast())', 'crate::relinquish(p.as_ptr().cast())'
            )
        if name == 'catalogue':
            for stmt, label, checked in [
                ('let strings_ok', 'arena', 1),
                ('let files_ok', 'files', 1),
                ('self.groups.reserve_exact', 'scriptGroupLabels_', 0),
                ('self.families.reserve_exact', 'families_', 0),
                ('self.indices.reserve_exact', 'filteredIndices_', 0),
            ]:
                code = replace(code, stmt, f'crate::tag(c"{label}",{checked}!=0); ' + stmt)
        if name == 'buffers':
            code = code.replace(
                'self.write(0, a.to_bytes(), false);',
                'crate::tag(c"string:xp_update_error",false); self.write(0, a.to_bytes(), false);',
            ).replace(
                'self.write(a.to_bytes().len(), b.to_bytes(), false);',
                'self.write(a.to_bytes().len(), b.to_bytes(), false);unsafe{crate::borrowed(c"error".as_ptr(),0,self.ptr())};',
            )
        if name == 'content':
            code = (
                code.replace('    values:', '    pub values:', 1)
                .replace('    labels:', '    pub labels:', 1)
                .replace('    phase:', '    pub phase:', 1)
            )
            code = code.replace(
                'self.values\n            .reserve_exact',
                'println!("rows {}",n);crate::tag(c"rowLabels_",false);self.values.reserve_exact',
            ).replace('self.rows.reserve_exact', 'crate::tag(c"rowItems_",false);self.rows.reserve_exact')
            # Label::join can allocate while filling rows on hosts with shorter inline strings.
            code = replace(
                code,
                'self.rows.reserve_exact(n);',
                'self.rows.reserve_exact(n); crate::tag(c"string:rows",false);',
            )
            code = code.replace(
                'let old = mem::replace',
                'println!("dirty {} {} {}",phase,self.phase,self.dirty as u8);let old = mem::replace',
            ).replace(
                'self.rows.clear();\n        self.values.clear();',
                'println!("rebuild {}",phase); crate::tag(c"string:rows",false);self.rows.clear();self.values.clear();',
            )
            code = code.replace(
                'self.rows.push(row);\n        }', 'self.rows.push(row); } unsafe {crate::remember_rows(c,self)};'
            )
            code = code.replace(
                'pub fn lend(&mut self, c: &Catalogue) {',
                'pub fn lend(&mut self, c: &Catalogue) { println!("lend {} {}",self.painting.kind,self.painting.phase); crate::tag(c"string:prepareText",false);',
            )
            code = code.replace(
                'match p.kind {\n            OTA => {',
                'if p.kind!=FONTS { println!("lend {} {}",p.kind,p.phase); crate::tag(c"string:prepareText",false); } match p.kind {\n            OTA => {',
            )
        (work / (name + '.rs')).write_text(code)
    (work / 'owner.rs').write_text(owner)

    # Select the X3 replay code on the host. Keep buffered drawing available too.
    paint = (
        read('paint').replace('super::super::catalog', 'crate::catalog').replace('crust_shipping', 'all()')
    )
    # Keep the live bank and its row metrics. Only NativeHost is a fixture.
    scene = work / 'app/scene'
    scene.mkdir(parents=True)
    # The staged paint module sits at crate root, outside crate::app.
    host = (APP / 'scene/list_host.rs').read_text()
    boundary = 'use super::painter::Canvas;'
    if host.count(boundary) != 1:
        raise ValueError('expected one start of native list services')
    host = host.split(boundary)[0]
    (scene / 'list_host.rs').write_text(host.replace('pub(in crate::app)', 'pub(crate)'))
    shutil.copytree(APP / 'scene/list_host', scene / 'list_host')
    paint = replace(paint, 'match view::prepare(', 'match observed_build(')
    paint = replace(paint, 'let Some(next) = self.build', 'sample(&old); let Some(next) = self.build')
    paint = replace(
        paint,
        'if !self.model.with(|m| m.publish(&old, &*next))',
        'self.interleave(); if !self.model.with(|m| observed_publish(m, &old, &*next))',
    )
    paint = replace(paint, 'mod replay;', 'pub(crate) mod replay;')
    paint = (
        paint.replace('let count = data.rows.len()', 'snapshot(c);let count = data.rows.len()')
        .replace('crate::app::theme_tokens', 'crate::theme_tokens')
        .replace('crate::app::frontlight::xp_panel_orientation()', '0')  # Portrait canvas fixture.
        .replace('l.help_font = 1322569422;', 'l.help_font = 10;')
        .replace(
            '(*self.canvas.cast::<Content>()).view.status =',
            'println!("unlend");(*self.canvas.cast::<Content>()).view.status =',
        )
    )
    (work / 'paint.rs').write_text(paint)
    shutil.copyfile(UPDATES / 'progress.rs', work / 'progress.rs')
    replay = read('replay')
    replay = (
        'use super::*; use panel::*; use panel::abi; use shown_list::{Describe,ShownList};\n'
        + replay[replay.index('use xp_ui::scene::Command;') :]
    )
    replay = replace(replay, 'mem::size_of::<Record>() == 72', 'mem::size_of::<Record>() <= 72')
    replay = replace(
        replay,
        'crate::app::epub::book_owner::log::with_tail(app.epub, 0, b"UI", message, &[]);',
        'log_bar(message);',
    )
    replay = replace(
        replay, 'unsafe extern "C" fn xp_update_replay(', 'pub(crate) unsafe extern "C" fn xp_update_replay('
    )
    replay = (
        replay.replace('crate::app::buttons::map_labels(&mut *chrome.as_mut_ptr().add(2).cast())',
                       'crate::mapped(chrome.as_mut_ptr())')
        .replace('let delivered = deliver', 'if !record.is_null(){buffers(canvas);} let delivered = deliver')
        .replace(
            '(*canvas.cast::<Content>()).view.status =',
            'println!("unlend");(*canvas.cast::<Content>()).view.status =',
        )
    )
    (work / 'replay.rs').write_text(replay)
    (work / 'current.rs').write_text(
        'pub ' + definition((APP / 'scene/shown_list.rs').read_text(), "unsafe fn current<'a>")
    )


def build(work, deps):
    driver(work)
    (work / 'canvas.inc').write_text(canvas())
    lib = work / 'trace.a'
    args = [
        'rustc',
        '--edition=2021',
        '--crate-type=staticlib',
        '-Cpanic=abort',
        '-Copt-level=1',
        '-Coverflow-checks=yes',
        '-Clto=thin',
        '--cfg',
        'feature="display-uc8253"',
        '-Ldependency=' + str(deps),
    ]
    for name in ('xp_ui', 'xp_core'):
        archive = max(deps.glob(f'lib{name}-*.rlib'), key=lambda p: p.stat().st_mtime)
        args += ['--extern', f'{name}={archive}']
    subprocess.run(
        [*args, work / 'driver.rs', '-o', lib],
        cwd=ROOT / 'rust',
        env=dict(os.environ, RUSTC_BOOTSTRAP='1'),
        check=True,
    )
    exe = work / 'trace'
    subprocess.run(
        [
            'c++',
            '-std=c++20',
            '-UNDEBUG',
            '-I',
            work,
            '-I',
            ROOT / 'lib/Memory',
            '-I',
            ROOT / 'rust/crates/xp-ffi/include',
            HERE / 'Trace.cpp',
            lib,
            '-o',
            exe,
        ],
        check=True,
    )
    return exe
