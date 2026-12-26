"""Exercise the target-only selection entry against the former C++ setting loan."""
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path('test').resolve()))
from rust_host import rust_link_flags


def between(source, start, stop):
    begin = source.index(start)
    return source[begin:source.index(stop, begin)]


out = Path('build/notes/directory')
headers = out / 'include'
headers.mkdir(exist_ok=True, parents=True)
ffi = Path('rust/crates/xp-ffi/src')
children = ffi / 'app/epub/children'
clip = (children / 'clip.rs').read_text()
entry = between(clip, '            // SelectionIo::Directory', '\n        }')
inputs = (children / 'selection_render/input.rs').read_text()
decls = between(inputs, '    pub(in crate::app::epub::children) fn xp_selection_directory',
                '    pub(in crate::app::epub::children) fn xp_selection_buttons')
decls = decls.replace('pub(in crate::app::epub::children)', 'pub')
setting = between((ffi / 'settings/table.rs').read_text(), 'pub(crate) fn record()', '/// What the board')
record = Path('rust/crates/xp-ui/src/settings/table/record.rs').resolve()
(out / 'entry.rs').write_text(f"""
#![no_std]
#![allow(dead_code)]
use core::ffi::CStr;
extern crate self as xp_ui;
pub mod settings {{
    pub mod table {{
        #[path = "{record}"] pub mod record;
        use record::Record;
        extern "C" {{ fn xp_settings_record() -> *mut u8; }}
        {setting}
    }}
}}
mod dictionary {{
    pub mod registry {{
        #[repr(transparent)]
        pub struct Registry([usize; 7]);
        impl Registry {{
            pub unsafe fn resolve(&self, name: &[u8]) -> bool {{
                xp_dictionary_registry(self, name.as_ptr(), name.len(), false)
            }}
        }}
        extern "C" {{
            pub fn xp_dictionary_registry(io: *const Registry, name: *const u8, len: usize, all: bool) -> bool;
        }}
    }}
}}
mod selection_render {{
    type Owner = *mut core::ffi::c_void;
    extern "C" {{ {decls} }}
}}
#[no_mangle]
pub unsafe extern "C" fn selection_available() -> bool {{
{entry}
}}
""")
subprocess.run(['rustc', '--edition=2021', '--crate-type=lib', '--emit=obj', '-O', '-Cpanic=abort',
                out / 'entry.rs', '-o', out / 'entry.o'], check=True)

native = Path('src/activities/reader/SelectionIo.cpp').read_text()
old = Path('test/notes/legacy/SelectionIo.cpp').read_text()
setup = between(old, '[](SelectionIo::Directory* slot,', ',\n    [](SelectionIo::Directory* slot)')
teardown = between(old, '[](SelectionIo::Directory* slot) {', ',\n    [](XpUiSelectionInput*')
(headers / 'directory.inc').write_text(
    between(native, 'namespace {\nstruct Directory', 'extern "C" bool xp_selection_held')
    + '\nstruct SelectionIo { using Directory = ::Directory; };\n'
    + f'auto setup = {setup};\nauto teardown = {teardown};\n')

# Trace card calls inside the existing physical test double, before failure injection.
stubs = Path('test/dictionary_engine/stubs')
header = (stubs / 'HalStorage.h').read_text().replace('../../hal_fake_strict.h', 'hal_fake_strict.h')
header = header.replace('inline size_t readCalls', 'inline std::vector<std::string> events;\ninline size_t readCalls')
for signature, action in [('HalFile open(const char* path, int flags = 0)', 'open'),
                          ('bool exists(const char* path)', 'exists'), ('HalFile openNextFile()', 'list')]:
    key = signature + ' {'
    assert header.count(key) == 1
    header = header.replace(key, key + f' events.push_back(std::string("{action}:") + path);')
(headers / 'HalStorage.h').write_text(header)
subprocess.run(['c++', '-std=c++20', '-DXP_FFI_HOST_BLOCK_HOOK', '-I', headers, '-Itest', '-I', stubs,
                '-Isrc/util', 'test/notes/Directory.cpp', 'src/util/DictionaryRegistry.cpp',
                out / 'entry.o', *rust_link_flags(), '-o', out / 'selection-compare'], check=True)
subprocess.run([out / 'selection-compare'], stdout=subprocess.DEVNULL, check=True)
