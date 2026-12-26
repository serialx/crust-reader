"""Exercise the shipping Settings and clip borrowers of the directory service."""
import os
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FFI = ROOT / 'rust/crates/xp-ffi/src'


def part(source, first, end):
    i = source.index(first)
    return source[i:source.index(end, i)]


def borrowers():
    reader = FFI / 'app/epub/children'
    selection = (ROOT / 'src/activities/reader/SelectionIo.cpp').read_text()
    board = (ROOT / 'src/SettingsBoard.cpp').read_text()
    rows = (FFI / 'app/settings/section/rows.rs').read_text()
    return {
        'folders.inc': (FFI / 'settings/folders.rs').read_text(),
        'registry.inc': (FFI / 'dictionary/registry.rs').read_text(),
        'settings.inc': board[board.index('namespace {\nstruct Folders'):],
        'selection.inc': part(selection, 'namespace {\nstruct Directory', 'extern "C" bool xp_selection_held'),
        'read.inc': part(rows, '    unsafe fn dictionary_value(', '    pub unsafe fn live('),
        'clip.inc': part((reader / 'clip.rs').read_text(), '            // SelectionIo::Directory', '\n        }'),
    }


def reference(tmp, source, text, archive):
    # The frozen native callbacks must run the old Rust owner even after
    # production stops exporting XpDictionaryRequest. Keep the five ABI
    # names private to this executable. Both copies share the byte algorithms.
    for name in ('mod', 'definition', 'lifecycle', 'lookup', 'abi', 'registry', 'engine', 'zip'):
        path = source / ('resolution.inc' if name == 'registry' else name + '.inc')
        if not path.exists():
            path = FFI / 'dictionary' / (name + '.rs')
        code = path.read_text().replace('pub(crate) mod html;', '')
        code = code.replace('#[no_mangle]\n', '')
        for entry in ('open', 'index', 'lookup', 'append', 'definition'):
            for visibility in ('pub', 'pub(crate)'):
                prefix = f'{visibility} unsafe extern "C" fn xp_dictionary_{entry}('
                code = code.replace(prefix, f'#[export_name = "frozen_{entry}"]\n' + prefix)
        (tmp / 'dictionary' / (name + '.rs')).write_text(code)
    deps = archive.resolve().parent / 'deps'
    # Pull only the shared codecs. Linking the whole core twice duplicates
    # its exported language tables in the same executable.
    core = FFI.parent.parent / 'xp-core/src'
    modules = f"""
extern crate self as xp_core;
#[path = "{core}/utf8.rs"] mod utf8;
#[path = "{core}/text.rs"] mod text;
#[path = "{core}/inflate/mod.rs"] mod inflate;
mod book_io {{ #[path = "{core}/book_io/txt.rs"] pub mod txt; }}
mod dictionary;
"""
    text = '#![feature(optimize_attribute)]\n' + text.replace(part(text, 'mod dictionary {', 'mod settings {'), modules)
    extra = ['-L', f'dependency={deps}']
    for dep in ('miniz_oxide', 'lexical_parse_float'):
        path = max(deps.glob(f'lib{dep}-*.rlib'), key=lambda f: f.stat().st_mtime_ns)
        extra.extend(['--extern', f'{dep}={path}'])
    return text, extra


def build(directory, source, side, archive):
    tmp = (directory / (side + '-rows')).resolve()
    tmp.mkdir()
    (tmp / 'dictionary').mkdir()
    # Link both probes against the same host runtime. The archive supplies
    # the C entry for the engine, so keep the probe's own scan private.
    reg = (source / 'registry.inc').read_text().replace('#[no_mangle]\n', '')
    (tmp / 'registry.rs').write_text(reg)
    (tmp / 'folders.rs').write_text((source / 'folders.inc').read_text())
    if side == 'new':
        (tmp / 'folder_order.rs').write_text((FFI / 'settings/folder_order.rs').read_text())
    native = (source / 'settings.inc').read_text()
    native = native.replace('new (std::nothrow) Folders', 'fail("folders") ? nullptr : new (std::nothrow) Folders')
    native = native.replace('DictionaryRegistry::sortByName(entries);', 'boardOrder(entries);')
    delete = 'delete static_cast<Folders*>(folders);'
    assert delete in native
    native = native.replace(delete, 'traceEntries(static_cast<Folders*>(folders)->entries); ' + delete)
    (tmp / 'registry-board.inc').write_text('extern "C" {\n' + native + '\n}\n' +
                                          (source / 'selection.inc').read_text())
    text = (HERE / 'dict/rows.in').read_text()
    for label, body in {
        'HEAP': part((FFI / 'lib.rs').read_text(), 'use core::alloc::{GlobalAlloc, Layout};', '#[no_mangle]'),
        'ABI': FFI / 'dictionary/abi.rs',
        'RECORD': FFI.parent.parent / 'xp-ui/src/settings/table/record.rs',
        'READ': (source / 'read.inc').read_text(),
        'CLIP': (source / 'clip.inc').read_text(),
        'BYTES': part((FFI / 'dictionary/mod.rs').read_text(), 'unsafe fn bytes', '\nmod definition;'),
    }.items():
        text = text.replace('@' + label + '@', str(body))
    extra = []
    if side == 'old':
        text, extra = reference(tmp, source, text, archive)
    (tmp / 'rows.rs').write_text(text)
    obj = tmp / 'librows.a'
    subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Clto=fat', '-O',
                    '-Cpanic=abort', *extra, tmp / 'rows.rs', '-o', obj], check=True, cwd=ROOT,
                   env={**os.environ, 'RUSTC_BOOTSTRAP': '1'})
    if side == 'new':
        return ['-DXP_TEST_REGISTRY_DISCOVERY', '-I', tmp, obj]
    return ['-DXP_FROZEN_DICTIONARY', '-I', tmp, obj]
