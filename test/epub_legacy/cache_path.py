"""Compare the shipping Home owner and Rust selector with the frozen Epub implementation."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / 'test'), str(ROOT / 'test/reader_lifecycle')]
from rust_host import cxx_command, rustc_cxx_link_args
from test_popup_resource import definition, replace_once

RUST = ROOT / 'rust/crates'
APP = RUST / 'xp-ffi/src/app'
HERE = Path(__file__).parent


def native_owner():
    source = (ROOT / 'src/activities/RustAppResources.cpp').read_text()
    return (definition(source, 'struct HomeIdentity {') + ';\n' +
            definition(source, 'extern "C" void* xp_home_epub(') + '\n' +
            definition(source, 'extern "C" void xp_home_cache('))


def fixture(out):
    (out / "app").mkdir()
    # The app1 oracle shares this recording boundary. It also exercises the
    # shipping book-kind selector, native reservation and XTC alternative.
    shutil.copy(RUST / 'xp-core/src/book/cache_key.rs', out)
    shutil.copy(APP / 'epub/book_owner/log.rs', out)
    shutil.copy(APP / 'result.rs', out)
    (out / 'fixture.rs').write_text('''
pub mod cache_key;
pub mod book { pub use crate::cache_key; }
mod result;
mod abi {
    pub type BookKind = u8;
    pub const BOOK_REFLOWABLE: u8 = 0;
    pub const BOOK_XTC: u8 = 1;
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Text { pub data: *const u8, pub len: usize }
    pub struct Resources { pub path_exists: unsafe extern "C" fn(Text) -> u8 }
}
mod resources {
    pub struct Text<'a>(pub &'a [u8]);
    impl Text<'_> {
        pub fn wire(&self) -> super::abi::Text { super::abi::Text::from_terminated(self.0) }
    }
}
mod app {
    use super::abi::Text;
    extern "C" {
        pub fn exists(name: Text) -> u8;
        fn remove_tree(name: Text) -> u8;
        fn rename_cache(from: Text, to: Text) -> u8;
        fn log_line(level: u8, tag: Text, text: Text);
    }
    pub struct XpEpubLeaves {
        pub path_remove_tree: unsafe extern "C" fn(Text) -> u8,
        pub path_rename: unsafe extern "C" fn(Text, Text) -> u8,
    }
    impl XpEpubLeaves {
        pub unsafe fn log_on(&self, _: u8) -> u8 { 1 }
        pub unsafe fn log_line(&self, level: u8, tag: Text, text: Text) { log_line(level, tag, text) }
    }
    pub struct App { pub epub: &'static XpEpubLeaves }
    pub fn app() -> Option<App> {
        Some(App { epub: &XpEpubLeaves { path_remove_tree: remove_tree, path_rename: rename_cache } })
    }
    #[cfg(not(cache_probe))]
    pub mod home_platform;
    pub(crate) use crate::{abi, resources};
    #[cfg(cache_probe)]
    pub mod home {
        use crate::{abi, resources::Text};
        pub mod candidate;
        pub(crate) fn open(r: &abi::Resources, t: &Text) -> Option<core::ptr::NonNull<core::ffi::c_void>> {candidate::open(r,t)}
    }
    pub mod epub {
        pub mod book_owner {
            use crate::{abi as app_abi, app::XpEpubLeaves};
            pub mod log { include!("log.rs"); }
        }
    }
}
'''.replace('include!("log.rs");', (out / 'log.rs').read_text()))


def main(out):
    fixture(out)
    (out / 'cache.rs').write_text(r'''
extern crate self as xp_core;
include!("fixture.rs");
use resources::Text;
use app::home as candidate;
extern "C" { fn compare(path: *const core::ffi::c_char) -> i32; }
#[no_mangle]
unsafe extern "C" fn open_book(name: *const core::ffi::c_char) -> *mut core::ffi::c_void {
    let path = Text(core::ffi::CStr::from_ptr(name).to_bytes_with_nul());
    candidate::open(&abi::Resources { path_exists: app::exists }, &path)
        .map_or(core::ptr::null_mut(), |book| book.as_ptr())
}
fn main() {
    let mut bytes = [0; cache_key::DIRECTORY_MAX + 1];
    let dir = cache_key::directory(u64::MAX, Some((u64::MAX, u32::MAX)), &mut bytes);
    assert_eq!(dir, b"/.crosspoint/epub_18446744073709551615_18446744073709551615_4294967295\0");
    let path = std::ffi::CString::new(std::env::args().nth(1).unwrap()).unwrap();
    assert_eq!(unsafe { compare(path.as_ptr()) }, 0);
}
''')
    (out / 'app/home').mkdir(parents=True)
    production = ROOT / 'lib/Epub'
    impl = (production / 'Epub.cpp').read_text()
    accessors = [definition(impl, f'const std::string& Epub::{method}()') for method in ('getCachePath', 'getPath')]
    if 'bool Epub::requireOwned()' in impl:
        accessors.extend([definition(impl, 'bool Epub::requireOwned()'),
                          'CssParser::~CssParser() { std::abort(); }',
                          'BookMetadataCache::~BookMetadataCache() { std::abort(); }'])
    original = (HERE / 'Epub.cpp').read_text()
    legacy = original[original.index('namespace {'):original.index('Epub::Epub(std::string')]
    shutil.copy(HERE / 'OwnerAllocations.h', out)
    source = (HERE / 'compare.cpp').read_text()
    source = replace_once(source, '// legacy', 'namespace legacy {\n' + legacy + '\n}')
    source = replace_once(source, '// accessors', '\n'.join(accessors))
    cpp = out / 'cache.cpp'
    source = replace_once(source, '// current', native_owner())
    cpp.write_text(source.replace('Storage.', 'recordingCard.').replace('HalFile source', 'RecordingSource source')
                   .replace('XpAppText', 'ProbeText'))
    paths = ['test/book_io/epub-stubs', 'lib/Epub', 'lib/Serialization', 'lib/Memory',
             'test/chapter_html_slim_parser/stubs']
    obj = out / 'cache.o'
    subprocess.run([*cxx_command(), '-std=c++20', '-UNDEBUG', '-include', 'algorithm',
                    *[f'-I{ROOT / p}' for p in paths], '-I', RUST / 'xp-ffi/include',
                    '-c', cpp, '-o', obj], check=True)
    binary = out / 'cache'
    candidate = (APP / 'home_platform/cache.rs').read_text()

    def build(code):
        (out / 'app/home/candidate.rs').write_text(code)
        subprocess.run(['rustc', '--edition=2021', '--cfg', 'cache_probe', '-Awarnings', out / 'cache.rs',
                        *rustc_cxx_link_args(obj), '-o', binary], cwd=ROOT / 'rust', check=True)

    build(candidate)
    for path in [*sorted((ROOT / 'test/epubs').glob('*.epub')), 'generated.epub', '/短.txt', '/books/a.md']:
        subprocess.run([binary, path], check=True)
    for before, after in [('(leaves.path_remove_tree)(name) != 0', 'true'),
                          ('(leaves.path_rename)(old, new)', '(leaves.path_rename)(new, old)'),
                          ('id.identified,', 'true,')]:
        build(replace_once(candidate, before, after))
        rejected = subprocess.run([binary, 'generated.epub'], capture_output=True)
        assert rejected.returncode and b'left: 1' in rejected.stderr, before


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        main(Path(tmp))
