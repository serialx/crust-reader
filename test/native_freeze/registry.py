"""Exercise the shipping Settings and clip borrowers of the directory service."""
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


def build(directory, source, side):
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
    (tmp / 'rows.rs').write_text(text)
    obj = tmp / 'librows.a'
    subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Clto=fat', '-O',
                    '-Cpanic=abort', tmp / 'rows.rs', '-o', obj], check=True, cwd=ROOT)
    if side == 'new':
        return ['-DXP_TEST_REGISTRY_DISCOVERY', '-I', tmp, obj]
    return ['-I', tmp, obj]
