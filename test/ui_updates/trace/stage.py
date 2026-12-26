"""Build the shipping update driver and its native canvas into one host process."""
from pathlib import Path
import shutil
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
    return text[start:text.index(last, start)]


def canvas():
    header = (NATIVE / 'UpdateCanvas.h').read_text()
    body = (NATIVE / 'UpdateCanvas.cpp').read_text()
    storage = (NATIVE / 'UpdateStorage.cpp').read_text()
    # The renderer double keeps source identity separate from its owner. A host
    # footer contains four 64-bit pointers, so align the same 18-word bank.
    src = header[header.index('struct UpdateCanvas {'):]
    src = replace(src, 'uint32_t record[18]', 'alignas(void*) uint32_t record[18]')
    src += between(body, 'UpdateCanvas::UpdateCanvas(', '#if !FREEINK_BAND_ONLY')
    src = replace(src, 'source->owner', 'renderer.owner')
    src += between(body, 'MappedInputManager::Labels UpdateCanvas::hintLabels', '#if !FREEINK_BAND_ONLY')
    src += between(body, 'void UpdateCanvas::clearManifest', '// Standard CRC')
    src += body[body.index('void UpdateCanvas::rebuildRowItems'):]
    src += 'XpUiPaint UpdateCanvas::rustResources() {return {this};}\n'
    src += between(storage, 'struct CatalogLoan', 'extern "C" {')
    src += 'extern "C" {\n' + between(storage, 'void xp_update_error', 'void xp_update_check')
    src += between(storage, 'bool xp_update_allocate', 'bool xp_update_active') + '}\n'
    # Observe actual vector operations. The hooks never access a row from an
    # old bank. Any release is recorded from operator delete, not the call site.
    for method in ("prepareText", "rebuildGroupRowItems", "rebuildFamilyRowItems"):
        start = f'void UpdateCanvas::{method}() {{'
        src = replace(src, start, start + f' Tag scope("string:{method}");')
    assign = 'c->errorMessage_.assign(msg).append(detail);'
    src = replace(src, assign, 'Tag scope("string:xp_update_error"); ' + assign)
    for kind, stmt in [('commands', 'auto replacement = makeUniqueNoThrow<XpUiCommand[]>(count);'),
                       ('arena', 'c->stringArena_ = makeUniqueNoThrow<char[]>(bytes);'),
                       ('files', 'c->files_ = makeUniqueNoThrow<UpdateCanvas::ManifestFile[]>(files);')]:
        if kind == 'commands':
            src = replace(src, stmt, f'Tag tag("{kind}"); {stmt}')
        else:
            src = replace(src, stmt, f'{{ Tag tag("{kind}"); {stmt} }}')
    for obj, call in [('scriptGroupLabels_', 'resize(groups)'), ('families_', 'resize(families)'),
                      ('filteredIndices_', 'reserve(families)'), ('rowLabels_', 'reserve(n)'),
                      ('rowItems_', 'reserve(n)')]:
        stmt = f'c->{obj}.{call};'
        src = replace(src, stmt, f'{{ Tag tag("{obj}"); {stmt} }}')
    src = replace(src, 'c->rowLabels_.reserve(n);', 'event("rows %zu", n); c->rowLabels_.reserve(n);')
    src = replace(src, 'if (!c->reserve(n)) return false;', '''
        event("reserve %u %u",n,c->capacity);
        const auto id=block(c->commands.get());
        const bool ok=c->reserve(n);
        event("bank %u %u %u %u",ok,c->capacity,id,block(c->commands.get()));
        if(!ok) return false;''')
    for key, hook in [
        ('    rebuildRowItems();', 'remember_rows(this);'),
        ('void UpdateCanvas::rebuildRowItems() {', 'event("rebuild %d",painting.phase);'),
        ('void UpdateCanvas::prepareRows() {', 'event("dirty %d %d %d",painting.phase,cachedPhase,int(rowsDirty_.load()));'),
        ('void UpdateCanvas::prepareText() {', 'event("lend %d %d",painting.kind,painting.phase);'),
        ('void UpdateCanvas::releaseText() {', 'event("unlend");'),
        ('void UpdateCanvas::clearManifest() {', 'event("clear");'),
        ('void xp_update_detach(UpdateCanvas* c) {', 'event("detach");'),
        ('void xp_update_release(UpdateCanvas* c) {', 'event("release");'),
        ('*rows = c->paintedRowCount();', 'snapshot(c);'),
        ('void* record = c->completed.record;', 'event("loan %d %d",replay,c->renderer.presentationSource()==record);'),
        ('if (c->painting.kind == XP_UI_UPDATE_FONTS) c->prepareText();', 'buffers(c);'),
        ('out[5] = hints.btn4;', 'for(int i=0;i<6;++i) label("chrome",i,out[i]);'),
        ('c->errorMessage_.assign(msg).append(detail);', 'label("error",0,c->errorMessage_.c_str());'),
        ('c->setFamilyStatus(c->families_[index], installed, false);','event("status %d %d",index,installed);'),
        ('c->buildFilteredIndices(group);', 'event("filter %d",group);'),
    ]:
        src = replace(src, key, key + '\n' + hook)
    return src


def driver(work):
    def read(file):
        return (UPDATES / f'{file}.rs').read_text()

    for name in ('driver.rs', 'panel.rs', 'services.rs'):
        shutil.copyfile(HERE / name, work / name)
    app = (APP / 'mod.rs').read_text()
    (work / 'locks.rs').write_text(between(app, 'struct RenderGuard {', 'fn request_update()')
        + 'impl App {' + definition(app, 'fn render_lock(&self)') + '}')
    manifest = read('manifest')
    for statement, event in [
        ('loan.groups.add(k).write(intern(self.field(g, b"label")?)?);',
         'mark!(c"fill-group", k, *loan.groups.add(k), 0);'),
        ('loan.files.add(at).write(File { name, size, crc });',
         'mark!(c"fill-file", name, size, crc);'),
        ('loan.families.add(families_seen).write(f);',
         'mark!(c"fill-family", f.name, f.description, f.mask); mark!(c"range", f.start, f.count, f.total);'),
    ]:
        manifest = replace(manifest, statement, statement + event)
    (work / 'manifest.rs').write_text(manifest)
    for name, file in [('sync', APP / 'sync.rs'), ('stable_owner', APP / 'stable_owner.rs'),
                       ('labels', UPDATES / 'labels.rs'), ('json', APP.parent / 'json.rs'), ('json_value', APP.parent / 'json_value.rs'),
                       ('model', UPDATES / 'model.rs'), ('manifest', work / 'manifest.rs')]:
        with (work / 'driver.rs').open('a') as out:
            print(f'#[path="{file}"] mod {name};', file=out)
    text = (APP / 'resources.rs').read_text()
    (work / 'text.rs').write_text(between(text, '#[derive(Default)]', '    pub fn copy(')
        + definition(text, 'pub fn copy(') + definition(text, 'pub fn assign(')
        + definition(text, 'pub fn assign_parts(') + definition(text, 'pub fn bytes(') + '}')
    mod = read('mod')
    parts = [between(mod, 'extern "C" {', 'pub(super) struct Screen'), definition(mod, 'fn name(kind:'),
             definition(mod, 'fn make('), definition(mod, 'impl Drop for Screen'), 'impl Screen {']
    for method in ('lock', 'error', 'exit'):
        parts.append(definition(mod, f'fn {method}('))
    for method in ('event', 'begin', 'joined', 'progress', 'install', 'picked', 'confirmed', 'action'):
        parts.append(definition(read('flow'), f'fn {method}('))
    parts.append('}')
    fonts = read('fonts')
    parts += [between(fonts, 'use manifest::', 'use xp_ui::'), definition(fonts, 'extern "C"'),
              'impl Screen {']
    for method in ('fn fail', 'fn load_fonts', 'unsafe fn fetch', 'unsafe fn family', 'fn activate',
                   'fn delete', 'unsafe fn download', 'fn retry'):
        parts.append(definition(fonts, method + '('))
    parts.append('}')
    jobs = read('jobs')
    parts += [between(jobs, 'struct Probe', 'impl Screen'), 'impl Screen {',
              definition(jobs, 'fn clear_cache('), '}']
    owner = replace('\n'.join(parts), 'xp_update_rows(self.canvas);',
                    'catalogue(self.canvas); xp_update_rows(self.canvas);')
    owner = replace(owner, 'xp_update_rows(self.canvas);', 'xp_update_rows(self.canvas); row_banks(self.canvas);')
    (work / 'owner.rs').write_text(owner)

    # Select the X3 replay code on the host. Keep buffered drawing available too.
    paint = read('paint').replace('super::super::catalog', 'crate::catalog').replace('target_os = "none"', 'all()')
    paint = replace(paint, 'match ffi::build(', 'match observed_build(')
    paint = replace(paint, 'let Some(next) = self.build', 'sample(&old); let Some(next) = self.build')
    paint = replace(paint, 'if !self.model.with(|m| m.publish(&old, &*next))',
                    'self.interleave(); if !self.model.with(|m| observed_publish(m, &old, &*next))')
    paint = replace(paint, 'mod replay;', 'pub(crate) mod replay;')
    (work / 'paint.rs').write_text(paint)
    shutil.copyfile(UPDATES / 'progress.rs', work / 'progress.rs')
    replay = read('replay')
    replay = 'use super::*; use panel::*; use panel::abi; use shown_list::{Describe,ShownList};\n' + replay[replay.index('use xp_ui::scene::Command;'):]
    replay = replace(replay, 'mem::size_of::<Record>() == 72', 'mem::size_of::<Record>() <= 72')
    replay = replace(replay, 'crate::app::epub::book_owner::log::with_tail(app.epub, 0, b"UI", message, &[]);',
                     'log_bar(message);')
    replay = replace(replay, 'unsafe extern "C" fn xp_update_replay(', 'pub(crate) unsafe extern "C" fn xp_update_replay(')
    (work / 'replay.rs').write_text(replay)
    (work / 'current.rs').write_text('pub ' + definition((APP / 'scene/shown_list.rs').read_text(), "unsafe fn current<'a>"))


def build(work, deps):
    driver(work)
    (work / 'canvas.inc').write_text(canvas())
    lib = work / 'trace.a'
    args = ['rustc', '--edition=2021', '--crate-type=staticlib', '-Cpanic=abort', '-Copt-level=1',
            '-Coverflow-checks=yes', '-Clto=thin', '--cfg', 'feature="display-uc8253"', '-Ldependency=' + str(deps)]
    for name in ('xp_ui', 'xp_core'):
        archive = max(deps.glob(f'lib{name}-*.rlib'), key=lambda p: p.stat().st_mtime)
        args += ['--extern', f'{name}={archive}']
    subprocess.run([*args, work / 'driver.rs', '-o', lib], cwd=ROOT / 'rust', check=True)
    exe = work / 'trace'
    subprocess.run(['c++', '-std=c++20', '-UNDEBUG', '-I', work, '-I', ROOT / 'lib/Memory',
                    '-I', ROOT / 'rust/crates/xp-ffi/include', HERE / 'Trace.cpp', lib,
                    '-o', exe], check=True)
    return exe
