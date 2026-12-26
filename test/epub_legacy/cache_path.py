"""Compare both cache selectors, storage order and diagnostics under injected faults."""
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command, rustc_cxx_link_args

RUST = ROOT / 'rust/crates'
HERE = Path(__file__).parent
with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    book = (RUST / 'xp-ffi/src/book.rs').read_text()
    exports = book[book.index('/// Home lends two distinct'):book.index('pub unsafe extern "C" fn xp_book_load')]
    exports = exports[:exports.rindex('#[cfg(not(target_os')].replace('#[cfg(target_os = "none")]', '')
    (out / 'cache.rs').write_text(f'''
extern crate self as xp_core;
pub mod book {{
    #[path="{RUST}/xp-core/src/book/cache_key.rs"] pub mod cache_key;
}}
#[path="{RUST}/xp-ffi/src/book/cache_path.rs"] mod cache_path;
{exports}
extern "C" {{ fn compare(path:*const core::ffi::c_char) -> i32; }}
fn main() {{
    let path=std::ffi::CString::new(std::env::args().nth(1).unwrap()).unwrap();
    // SAFETY: compare reads the terminated name synchronously.
    assert_eq!(unsafe {{compare(path.as_ptr())}},0);
}}
''')
    source = (HERE / 'compare.cpp').read_text()
    for name, path in [('legacy', HERE / 'Epub.cpp'), ('current', ROOT / 'lib/Epub/Epub.cpp')]:
        body = path.read_text()
        if name == 'current':
            start = body.index('extern "C" const char* xp_native_epub_name')
            definition = body[body.index('struct XpBookName {'):start]
            source = source.replace('// current', definition + '// current')
        else:
            start = body.index('namespace {')
        methods = body[start:body.index('Epub::Epub(std::string')]
        source = source.replace('// ' + name, 'namespace ' + name + ' {\n' + methods + '\n}')
    cpp = out / 'cache.cpp'
    cpp.write_text(source)
    obj = out / 'cache.o'
    subprocess.run([*cxx_command(), '-std=c++20', '-I', RUST / 'xp-ffi/include',
                    '-c', cpp, '-o', obj], check=True)
    binary = out / 'compare'
    subprocess.run(['rustc', '--edition=2021', out / 'cache.rs', *rustc_cxx_link_args(obj),
                    '-o', binary], cwd=ROOT / 'rust', check=True)
    for fixture in sorted((ROOT / 'test/epubs').glob('*.epub')):
        subprocess.run([binary, fixture], check=True)
    subprocess.run([binary, 'generated.epub'], check=True)
    for mutation in ('skip-removal', 'reverse-rename'):
        # Corrupt only the production adapter and demand a mismatch.
        original, replacement = {
            'skip-removal': ('|| Storage.removeDir(sections.c_str())', '|| true'),
            'reverse-rename': ('Storage.rename(legacy, path)', 'Storage.rename(path, legacy)'),
        }[mutation]
        assert source.count(original) == 1
        cpp.write_text(source.replace(original, replacement))
        subprocess.run([*cxx_command(), '-std=c++20', '-I', RUST / 'xp-ffi/include',
                        '-c', cpp, '-o', obj], check=True)
        subprocess.run(['rustc', '--edition=2021', out / 'cache.rs', *rustc_cxx_link_args(obj),
                        '-o', binary], cwd=ROOT / 'rust', check=True)
        rejected = subprocess.run([binary, 'generated.epub'], capture_output=True)
        assert rejected.returncode and b'left: 1' in rejected.stderr, mutation
