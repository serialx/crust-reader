from test_part import positive_only
from legacy_page_native import source as legacy_page_source
"""Exercise extracted native child leaves with real nullable object allocation."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from test_child_metadata_faults import physical_fixture
from test_child_parent import replace_once
from test_popup_resource import definition, native_leaf

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import rust_link_flags

NATIVE = ROOT / 'src/activities/reader/RustEpubResources.cpp'
MEMORY = ROOT / 'lib/Memory/Memory.h'
LEGACY_OWNER = ROOT / 'test/ui_runtime/native_oracle/OwnedLegacyActivity.h.txt'
ALLOCATOR = r'''
#include <new>
#include <cstddef>
static int failOuterAfter = -1;
static int outerAttempts, failedOuterAttempt = -1, finishCount;
static std::size_t outerSizes[2];
static void* expectedExtractor;
static bool checkExtractor, imageSourceExists;
static unsigned extractorInstalls, extractorClears, imageExtractions, imageDecodes;
static void requireExtractor();
void* operator new(std::size_t size, const std::nothrow_t&) noexcept {
  const int attempt = outerAttempts++;
  if (attempt < 2) outerSizes[attempt] = size;
  if (attempt == failOuterAfter) {
    failedOuterAttempt = attempt;
    return nullptr;
  }
  return ::operator new(size);
}
'''


def digest(data):
    return hashlib.sha256(data).hexdigest()


def fixture(native):
    source = physical_fixture()
    image = (ROOT / 'lib/Epub/Epub/blocks/ImageBlock.cpp').read_text()
    source = replace_once(source, 'struct Epub {', '''struct Epub {
      bool extractItemToFile(const char* source, const char* destination) {
        assert(this == expectedExtractor && lockDepth == 1 && !modelDepth);
        assert(std::string(source) == "OPS/unseen.png" && std::string(destination) == "/cache/unseen.png");
        assert(!imageSourceExists); imageSourceExists = true; ++imageExtractions; return true;
      }
''')
    before = 'struct ImageBlock {\n  static void releaseRenderCache() { event("images"); }\n  static void setExtractor(void*, void*) { event("extractor"); }\n};'
    source = replace_once(source, before, '''struct ImageBlock {
      using ExtractFn = bool (*)(void*, const char*, const char*);
      static void* extractCtx;
      static ExtractFn extractFn;
      static void releaseRenderCache() { event("images"); }
      static void setExtractor(void*, ExtractFn);
    };
    void* ImageBlock::extractCtx = nullptr;
    ImageBlock::ExtractFn ImageBlock::extractFn = nullptr;
''' + 'void ImageBlock::setExtractor(void* owner, ExtractFn fn) { extractCtx=owner; extractFn=fn; }' + '''
    static void requireExtractor() {
      if (checkExtractor && (ImageBlock::extractCtx != expectedExtractor || !ImageBlock::extractFn)) {
        std::fprintf(stderr, "EXPECTED_ASSERTION: SYNC_EXTRACTOR_RESTORED\\n"); std::exit(42);
      }
    }
''' + definition((HERE/'native_book_reference_fixture.inc').read_text(), 'struct BookHandle').replace('ReferenceImage::', 'ImageBlock::') + ';\n' + '''
    // The frozen fixture externally owns Epub; this temporary facade only adapts its handle.
    static BookHandle book(void* raw) {
      return {std::shared_ptr<Epub>(static_cast<Epub*>(raw), [](Epub*) {})};
    }
''')
    source = replace_once(source, 'void requestUpdate() { event("update"); }',
                           'void requestUpdate() { requireExtractor(); event("update"); }')
    old = definition(source, 'template <class T, class... A>\nstd::unique_ptr<T> makeUniqueNoThrow(')
    source = replace_once(source, old, '#include "' + str(MEMORY) + '"')
    owner = LEGACY_OWNER.read_text()
    for include in ('#pragma once\n', '#include <Memory.h>\n', '#include "Activity.h"\n'):
        owner = replace_once(owner, include, '')
    source = replace_once(source, 'using Activity = Child;', 'using Activity = Child;\n' + owner + r'''
    // Only the historical navigation hooks consume the wrapper in this fixture.
    static std::unique_ptr<Child> takeNativeChild(void* raw) {
      std::unique_ptr<OwnedLegacyActivity> owner(static_cast<OwnedLegacyActivity*>(raw));
      assert(owner && owner->activity);
      return std::move(owner->activity);
    }
''')
    source = replace_once(source, 'owner.startActivityForResult(std::unique_ptr<Child>(static_cast<Child*>(raw)),',
                          'owner.startActivityForResult(takeNativeChild(raw),')
    source = replace_once(source, 'activityManager.replaceActivity(std::unique_ptr<Child>(static_cast<Child*>(child)));',
                          'activityManager.replaceActivity(takeNativeChild(child));')
    source = replace_once(source, '[](void*) { assert(false && "historical child fixture cannot finish"); }',
                          '[](void*) { ++finishCount; }')
    cases = (HERE / 'child_native_faults.cpp').read_text()
    cases = replace_once(cases, '// ACTUAL_OWNED_TEXT', definition(native, 'std::string owned(XpAppText value)'))
    for leaf in ('selection', 'dictionary', 'footnote', 'clippings', 'sync'):
        if leaf in ('clippings', 'sync'):
            sys.path.insert(0, str(ROOT / 'test/reader_children'))
            from oracle_sources import native_text
            selected = native_text('src/activities/reader/RustEpubResources.cpp')
        else:
            selected = native
        cases = replace_once(cases, '/* ACTUAL_' + leaf.upper() + ' */', native_leaf(selected, 'child_' + leaf))
    cases = replace_once(cases, '/* ACTUAL_INSTALL_EXTRACTOR */', definition((HERE/'native_book_reference_fixture.inc').read_text(), 'static const auto referenceExtractor =').split('=', 1)[1].strip().replace('ReferenceImage::', 'ImageBlock::'))
    return ALLOCATOR + source + cases


def main():
    native = legacy_page_source(NATIVE.read_text())
    paths = [NATIVE, MEMORY, LEGACY_OWNER, HERE / 'child_native_faults.cpp', HERE / 'child_session_rust.inc',
             HERE / 'child_parent_oracle.cpp', HERE / 'child_session_fixture.h',
             HERE / 'test_child_native_faults.py', HERE / 'native_book_reference_fixture.inc', HERE / 'test_child_metadata_faults.py',
             ROOT / 'lib/Epub/Epub/blocks/ImageBlock.cpp',
             ROOT / 'rust/crates/xp-ffi/src/app/epub/sync.rs']
    hashes = {str(path.relative_to(ROOT)): digest(path.read_bytes()) for path in paths}
    try:
        with tempfile.TemporaryDirectory(prefix='reader-native-child-faults-') as directory:
            work = Path(directory)
            flags = rust_link_flags()

            def run(name, contents, archive=None):
                source = work / (name + '.cpp')
                source.write_text(fixture(contents))
                binary = work / name
                link = flags if archive is None else rust_link_flags(archive=str(archive))
                subprocess.run(['c++', '-std=c++20', '-UNDEBUG', '-O0', '-fsanitize=address,undefined',
                                '-fno-sanitize-recover=all', '-DXP_FFI_HOST_FAULT_INJECTION',
                                '-DXP_STRIP_RENDER=0', '-I', str(HERE), str(source), *link, '-o', str(binary)], check=True)
                return subprocess.run([str(binary)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)

            baseline = run('native-child', native)
            assert baseline.returncode == 0, baseline.stderr.decode(errors='replace')
            assert baseline.stdout.endswith(b'native child allocation: 18 outer cases; three Rust sync capture failures; no lost Pages or captures\n')
            if positive_only():
                return
            for leaf in ('child_selection', 'child_dictionary', 'child_footnote'):
                original = native_leaf(native, leaf)
                before = ('for (auto& page : pages) page.release();' if leaf == 'child_selection'
                          else 'if (!child) page.release();')
                changed = replace_once(original, before, '(void)child;')
                altered = replace_once(native, original, changed)
                rejected = run(leaf + '-consumes-on-failure', altered)
                assert rejected.returncode != 0
                assert b'AddressSanitizer' in rejected.stderr and (
                    b'heap-use-after-free' in rejected.stderr or b'double-free' in rejected.stderr), rejected.stderr.decode(errors='replace')
                print(json.dumps(dict(test_name='reader_child_native_faults', outer_cases=18,
                    outer_stages=['success', 'wrapper allocation failure', 'child allocation failure'],
                    rust_sync_capture_faults=3, fixture_sha256=hashes, native_source_sha256=digest(native.encode()),
                    scope='actual extracted child leaves, OwnedLegacyActivity.h helper and Memory.h nothrow allocation; Rust ownership and sync capture paths',
                    limitations=['native child classes and Page are physical fakes; position conversion uses the historical marker',
                                 'only historical push/replace hooks unwrap owners; real App wrapper lifetime is covered separately',
                                 'retained native vector/string internal allocation safety is explicitly deferred O4/O5 debt'],
                    baseline_stdout_sha256=digest(baseline.stdout), mutant=leaf + '-consumes-on-failure',
                    kind='production-native', mutant_source_sha256=digest(altered.encode()),
                    mutant_returncode=rejected.returncode, mutant_stderr_sha256=digest(rejected.stderr))), flush=True)
            copied_repo = work / 'source'
            copied_rust = copied_repo / 'rust'
            shutil.copytree(ROOT / 'rust', copied_rust, ignore=shutil.ignore_patterns('target', '__pycache__'))
            for name in ('scripts', 'lib', 'src'):
                (copied_repo / name).symlink_to(ROOT / name, target_is_directory=True)
            sync = copied_rust / 'crates/xp-ffi/src/app/epub/sync.rs'
            changed = replace_once(sync.read_text(),
                '            self.set_book_extractor(&access, Some(book));', '')
            sync.write_text(changed)
            target = work / 'target'
            subprocess.run(['cargo', 'build', '--manifest-path', str(copied_rust / 'Cargo.toml'),
                            '--target-dir', str(target), '-p', 'xp-ffi', '--release', '--locked',
                            '--features', 'app-test,sd-font-catalog'], cwd=copied_rust, check=True)
            rejected = run('sync-extractor-not-restored', native, target / 'release/libxp_ffi.a')
            assert rejected.returncode == 42 and rejected.stderr == b'EXPECTED_ASSERTION: SYNC_EXTRACTOR_RESTORED\n'
            print(json.dumps(dict(test_name='reader_child_native_faults',
                sync_recovery='all three allocation failures retain extractor; third renders an uncached source through real Rust image policy',
                physical_limits='book source and files are physical fakes; historical native install observation feeds shipping Rust extraction and PNG decoding',
                mutant='sync-extractor-not-restored', returncode=rejected.returncode,
                mutant_source_sha256=digest(changed.encode()))), flush=True)
    finally:
        for path in paths:
            assert digest(path.read_bytes()) == hashes[str(path.relative_to(ROOT))]


if __name__ == '__main__':
    main()
