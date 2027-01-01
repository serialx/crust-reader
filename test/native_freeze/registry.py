"""Link the host dictionary, registry and definition page probes."""
import os
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FFI = ROOT / 'rust/crates/xp-ffi/src'


def part(source, first, end):
    i = source.index(first)
    return source[i:source.index(end, i)]


def pages():
    root = FFI / 'app/epub'
    owner = (root / 'section_owner/definition.rs').read_text()
    validate = (root / 'page_owner.rs').read_text()
    native = (ROOT / 'src/util/DictHtmlPages.cpp').read_text()
    return {
        'page-storage.inc': part(native, '    .reserve =', '\n};') + '\n',
        'page-owner.inc': part(owner, '#[repr(C)]', 'const PATH:'),
        'page-validate.inc': part(validate, '    pub(super) fn validate_arena', '    pub(super) fn load('),
        'page-reserve.inc': part(owner, '    if !(XP_HTML_STORAGE.reserve)', '    let path = Text::copy('),
        'page-clear.inc': part(owner, '    if count == 0 {', '        log::message('),
    }


def page_probe(tmp, source):
    core = FFI.parent.parent / 'xp-core/src'
    codec = (core / 'page/mod.rs').read_text()
    # Only the decoder is used. Keep the full wire scanner and record checks.
    imports = 'pub mod probe;\npub mod render;'
    assert codec.count(imports) == 1
    (tmp / 'page.rs').write_text(codec.replace(imports, ''))
    owner = (source / 'page-owner.inc').read_text().replace('pub(in crate::app::epub)', 'pub(super)')
    validate = (source / 'page-validate.inc').read_text()
    boundary = 'Page::validate_arena(arena)'
    assert owner.count(boundary) == 1
    owner = owner.replace(boundary, '''{
        if !page_appended(pages, visible) { return Err(page::Error::Invalid); }
        Page::validate_arena(arena)
    }''')
    probe = (HERE / 'dict/pages.in').read_text()
    return (probe.replace('@SECTION@', str(core / 'section/mod.rs'))
            .replace('@OWNER@', owner + 'struct Page; impl Page {\n' + validate + '}')
            .replace('@RESERVE@', (source / 'page-reserve.inc').read_text())
            .replace('@CLEAR@', (source / 'page-clear.inc').read_text()))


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
        'read.inc': part(rows, '    fn dictionary_value(', '    pub fn live('),
        'clip.inc': part((reader / 'clip.rs').read_text(), '            // SelectionIo::Directory', '\n        }'),
    }


def reference(tmp, source, text):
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
    return text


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
    # rows.in is a no_std staticlib even on Darwin. Link the device's
    # abort handler with the fixture allocator.
    heap = part((FFI / 'lib.rs').read_text(), 'use core::panic::PanicInfo;', '#[no_mangle]')
    guard = '#[cfg(all(target_os = "none", not(crust_board)))]\n#[panic_handler]'
    assert heap.count(guard) == 1, 'expected one guarded panic handler in xp-ffi/src/lib.rs'
    text = (HERE / 'dict/rows.in').read_text()
    for label, body in {
        'HEAP': heap.replace(guard, '#[panic_handler]'),
        'ABI': FFI / 'dictionary/abi.rs',
        'RECORD': FFI.parent.parent / 'xp-ui/src/settings/table/record.rs',
        'READ': (source / 'read.inc').read_text(),
        'CLIP': (source / 'clip.inc').read_text(),
        'BYTES': part((FFI / 'dictionary/mod.rs').read_text(), 'unsafe fn bytes', '\nmod definition;'),
    }.items():
        text = text.replace('@' + label + '@', str(body))
    if side == 'new':
        # This fixture owns only the dictionary prefix. It lends the current
        # choice to the matcher without forming a complete Settings view.
        text = text.replace('bank.dictionary_value()',
                            'bank.dictionary_value(|name| name == CStr::from_ptr(text(at::dictionaryName)))')
    # Both generated owners use the allocator extracted from the current runtime.
    deps = archive.resolve().parent / 'deps'
    crates = ['crust_sys']
    if side == 'old':
        text = reference(tmp, source, text)
        crates.extend(['miniz_oxide', 'lexical_parse_float'])
    else:
        text = '#![feature(optimize_attribute)]\n' + text
    extra = ['-L', f'dependency={deps}']
    for dep in crates:
        path = max(deps.glob(f'lib{dep}-*.rlib'), key=lambda f: f.stat().st_mtime_ns)
        extra.extend(['--extern', f'{dep}={path}'])
    (tmp / 'rows.rs').write_text(text + page_probe(tmp, source))
    obj = tmp / 'librows.a'
    subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Clto=fat', '-O',
                    '-Cpanic=abort', *extra, tmp / 'rows.rs', '-o', obj], check=True, cwd=ROOT,
                   env={**os.environ, 'RUSTC_BOOTSTRAP': '1'})
    if side == 'new':
        return ['-DXP_TEST_REGISTRY_DISCOVERY', '-I', tmp, obj]
    return ['-DXP_FROZEN_DICTIONARY', '-I', tmp, obj]
