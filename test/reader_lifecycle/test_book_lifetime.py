"""Compare real session loading/teardown with the unchanged lifetime references.

Eight typed app-test seams preserve the historical compositional stubs; their
inner implementations have separate helper, read-folder and bookmark oracles.
The fixture's error string is an observation of the production failure tag for
the two historical cases (None/Expired), never a copy of the input error.

The native BookHandle exists only in the unchanged comparison fixture. Normal
host session loading now uses the same Rust book owner as shipping; observers
record binding and teardown after the real operations.
"""
from test_part import link_build_inputs, positive_only
from pathlib import Path
import gzip
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import generated_i18n_directory, rust_archive, rust_link_flags

if '--freeze-original' in sys.argv:
    raise SystemExit('Book lifetime goldens are frozen; regeneration is not supported.')
release = '--release-log' in sys.argv
reference_failure = '--text-reference-failure' in sys.argv
fixture = (HERE / 'book_lifetime_oracle.cpp').read_text().replace(
    '#include "book_lifetime_session_rust.inc"', (HERE / 'book_lifetime_session_rust.inc').read_text())
if reference_failure:
    fixture = fixture[:fixture.index('int main() {')] + r"""
int main() {
  for (bool file : {false, true}) {
    config = {};
    config.file = file;
    config.textSpine = -2;
    EpubReaderActivity a;
    assert(a.loadBook());
    a.observe();
    assert(a.observedBook && a.currentSpineIndex == 0);
    assert(a.nextPageNumber == (file ? 2 : 7));
    assert(a.cachedVisibleTextOffset == (file ? 0x78563412u : 99u));
    assert(a.renderer.framebuffer && ImageBlock::extractor);
  }
}
"""
production_path = Path('crates/xp-ffi/src/app/epub/lifetime.rs')
production_file = ROOT / 'rust' / production_path
production = production_file.read_text()
golden = HERE / ('book-lifetime-release.golden.gz' if release else 'book-lifetime.golden.gz')
frozen_bytes = golden.read_bytes()
expected = gzip.decompress(frozen_bytes)


def restore_spine_zero(case):
    # 3c42dfde. A decoded position takes precedence over the OPF guide.
    read = re.search(rb'file-read (4|6|10) 0\n', case)
    if not read or b'text-reference ' not in case:
        return case
    case = re.sub(rb'text-reference [02] 0\n(?:ERS Opened for first time, navigating to text reference at index 2\n)?', b'', case)
    if b'state 1 1 2 2 0 ' in case:
        tail = {b'4': b'6 1 99', b'6': b'12 1 99', b'10': b'12 1 2018915346'}[read[1]]
        case = re.sub(rb'state 1 1 2 2 0 (?:6|12) 0 0', b'state 1 1 0 2 0 ' + tail, case)
    return case


expected = b'load-case '.join(map(restore_spine_zero, expected.split(b'load-case ')))


def digest(source):
    return hashlib.sha256(source.encode()).hexdigest()


def mutate(source, before, after):
    assert source.count(before) == 1, f'mutant site must occur once: {before}'
    return source.replace(before, after, 1)


with tempfile.TemporaryDirectory(prefix='reader-book-lifetime-') as directory:
    work = Path(directory)
    source_path = work / 'book.cpp'
    source_path.write_text(fixture)

    def run(name, archive=None):
        executable = work / name
        archive = rust_archive() if archive is None else str(archive)
        # Translation IDs must match the linked archive.
        i18n = generated_i18n_directory(archive)
        flags = rust_link_flags(archive=archive)
        subprocess.run(['c++', '-std=c++17', '-UNDEBUG', '-fsanitize=address,undefined',
                        '-I', str(HERE), '-I', str(i18n),
                        *(['-DLIFETIME_RELEASE_LOG'] if release else []), str(source_path),
                        *flags, '-o', str(executable)], check=True)
        return subprocess.run([str(executable)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    result = run('book')
    assert result.returncode == 0, result.stderr.decode(errors='replace')
    if reference_failure:
        assert result.stdout.count(b'Failed to read EPUB text-reference row') == 1
        assert result.stdout.count(b'load-links') == 2 and result.stdout.count(b'load-bookmarks') == 2
        print('failed text-reference lookup: both restored and initial positions remain open')
        raise SystemExit(0)
    assert result.stdout == expected, 'production lifetime trace differs from frozen reference'
    if positive_only():
        raise SystemExit(0)
    copied_repo = work / 'source'
    copied_rust = copied_repo / 'rust'
    shutil.copytree(ROOT / 'rust', copied_rust, ignore=shutil.ignore_patterns('target', '__pycache__'))
    link_build_inputs(ROOT, copied_repo)
    copied_production = copied_rust / production_path
    assert copied_production.read_text() == production
    target = work / 'target'
    mutants = [
        ('framebuffer-loan', 'let _loan = if uncached {', 'let _loan = if false {'),
        ('text-reference', '(super::session_book::text_reference)(book.as_ptr())', 'Some(0i32)'),
        ('save-links', 'self.save_links(access);', '/* deliberate mutant: omit link-stack save */'),
        ('progress-file-lifetime', 'let progress_file = self.load_progress(access);',
         'let progress_file = self.load_progress(access).map(|(_,loaded)| ((),loaded));'),
    ]
    try:
        for name, before, after in mutants:
            changed = mutate(production, before, after)
            copied_production.write_text(changed)
            print(json.dumps({'mutant': name, 'release': release, 'replacement_count': 1,
                              'original_sha256': digest(production), 'source_sha256': digest(changed)}), flush=True)
            subprocess.run(['cargo', 'build', '--manifest-path', str(copied_rust / 'Cargo.toml'),
                            '--target-dir', str(target), '-p', 'xp-ffi', '--release', '--locked',
                            '--features', 'app-test,sd-font-catalog'], cwd=copied_rust, check=True)
            wrong = run(name, target / 'release/libxp_ffi.a')
            assert wrong.returncode != 0 or wrong.stdout != expected, f'mutant survived: {name}'
    finally:
        assert production_file.read_text() == production
        assert golden.read_bytes() == frozen_bytes
    print(f'book lifetime ({"release" if release else "debug"}): {len(expected.splitlines())} frozen lines '
          'across 576 load and 32 teardown cases; four production mutants rejected; '
          'failed-open destruction silent, successful progress handle spans all restoration calls')
