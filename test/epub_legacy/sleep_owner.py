"""Compare the native sleep owner with the frozen resolved-cache facade."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(ROOT / 'test'), str(ROOT / 'test/reader_lifecycle')]
from rust_host import cxx_command
from test_popup_resource import definition, replace_once


def owner(directory, codec):
    source = (directory / 'Epub.cpp').read_text()
    methods = ['const std::string& Epub::getCachePath()', 'const std::string& Epub::getPath()',
               'std::string Epub::getCoverBmpPath(', 'std::string Epub::getThumbBmpPath(int']
    if 'bool Epub::requireOwned()' in source:
        methods.append('bool Epub::requireOwned()')
        # Neither of these objects may be constructed for a resolved cache.
        codec += '\nCssParser::~CssParser() { std::abort(); }\nBookMetadataCache::~BookMetadataCache() { std::abort(); }'
    return codec + '\n' + '\n'.join(definition(source, method) for method in methods)


def run(out, directory, code):
    paths = ['test/book_io/epub-stubs', 'lib/Epub', 'lib/Serialization', 'lib/Memory',
             'rust/crates/xp-ffi/include', 'test/chapter_html_slim_parser/stubs']
    source = out / 'owner.cpp'
    source.write_text(replace_once((HERE / 'sleep_owner.cpp').read_text(), '// OWNER', code))
    subprocess.run([*cxx_command(), '-std=c++20', '-UNDEBUG', '-include', 'algorithm',
                    '-I', directory, '-iquote', HERE, *[f'-I{ROOT / p}' for p in paths], source, '-o', out / 'owner'], check=True)
    books = sorted((ROOT / 'test/epubs').glob('*.epub'))
    data = subprocess.check_output([out / 'owner', *books, '/book.txt', '/a long generated name/책.md'])
    return data.splitlines()


def compare(before, after):
    assert len(before) == len(after)
    high = [0, 0]
    for index, (left, right) in enumerate(zip(before, after)):
        if index % 10 in (0, 9):
            old, new = (list(map(int, row.split())) for row in (left, right))
            assert old[2] == new[2] == 0, 'release'
            assert old[0] >= new[0] and old[1] >= new[1], 'heap'
            high = [max(high[k], new[k]) for k in (0, 1)]
        else:
            assert left == right, 'target'
    return high


with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    directory = ROOT / 'lib/Epub'
    source = (ROOT / 'src/activities/boot_sleep/SleepFiles.cpp').read_text()
    codec = '\n'.join(definition(source, 'extern "C" ' + name) for name in
                      ('Epub* xp_native_sleep_codec(', 'void xp_native_sleep_codec_drop('))
    parent = run(out, HERE, owner(HERE, (HERE / 'SleepCodec.inc').read_text()))
    code = owner(directory, codec)
    candidate = run(out, directory, code)
    print('Host peak / largest', compare(parent, parent), compare(parent, candidate))
    for old, new, reason in [('if (cropped)', 'if (!cropped)', 'target'), ('delete epub;', '(void)epub;', 'release')]:
        mutant = run(out, directory, replace_once(code, old, new))
        try:
            compare(parent, mutant)
        except AssertionError as error:
            assert str(error) == reason
        else:
            raise AssertionError(f'accepted {reason} fault')
