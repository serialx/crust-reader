"""Compile the J5D reference and current native owners in separate host processes."""
import argparse
import os
from itertools import zip_longest
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import registry

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
READER = ROOT / 'src/activities/reader'
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command, rust_link_flags


def between(text, first, last=None):
    start = text.index(first)
    return text[start:text.index(last, start) if last else None]


def dictionary():
    util = ROOT / 'src/util'
    files = {name: (util / name).read_text() for name in (
        'Dictionary.cpp', 'Dictionary.h', 'DictionaryIo.h', 'DictionaryBuffer.h', 'StringUtils.h',
        'DictionaryRegistry.cpp', 'DictionaryRegistry.h', 'DictHtmlPages.h', 'DictZip.cpp', 'DictZip.h')}
    files['DefinitionPayload.h'] = (READER / 'DefinitionPayload.h').read_text()
    lookup = (READER / 'RustReaderLookup.cpp').read_text()
    leaves = (READER / 'RustEpubResources.cpp').read_text()
    files['DefinitionPayload.h'] = files['DefinitionPayload.h'].replace('util/', '').replace('#include <EpdFontFamily.h>\n', '')
    files['native.inc'] = '\n'.join((
        between((util / 'DictHtmlPages.cpp').read_text(), 'bool HtmlPages::reserve(', '#ifndef XP_APP_TEST'),
        between((READER / 'DefinitionPayload.cpp').read_text(), 'static_assert(sizeof(DefinitionPayload)'),
        between(lookup, 'namespace readerLookup {', '#ifdef XP_APP_TEST'),
        between(lookup, 'void popupLayout('),
        between((READER / 'DictionaryUiBindings.cpp').read_text(), 'XpUiDefinitionLayout dictionaryUiDefinitionLayout('),
        between((ROOT / 'src/vocabulary/VocabularyStore.cpp').read_text(), 'namespace {', 'extern "C" int64_t xp_notes_id'),
        'const auto commit = ' + between(leaves, '.child_definition_payload_commit =',
                                          '.child_definition_selection_view').split('=', 1)[1].rstrip().rstrip(',') + ';',
    ))
    files['native.inc'] += '\n' + between((util / 'DictHtmlPages.cpp').read_text(),
                                        'bool writeNormalizedXhtml(', '}  // namespace')
    sys.path.insert(0, str(ROOT / 'test/reader_lifecycle'))
    from test_popup_resource import native_leaf
    files['HeaderBackTapTarget.h'] = (ROOT / 'src/components/HeaderBackTapTarget.h').read_text()
    for name in ('child_definition_layout', 'child_definition_headword', 'child_dictionary_popup_layout'):
        files['native.inc'] += f'\nconst auto {name} = {native_leaf(leaves, name)};'
    files.update(registry.borrowers())
    files.update(registry.pages())
    return files


def compare(old, new):
    with old.open('rb') as a, new.open('rb') as b:
        case = b''
        for i, (x, y) in enumerate(zip_longest(a, b, fillvalue=b''), 1):
            if x.startswith(b'case '):
                case = x.strip()
            if x != y:
                return f'{case!r} event {i}: {x[:100]!r} != {y[:100]!r}'
    return None


def run(directory, suite, files, flags, faults, archive=None):
    old = HERE / 'frozen' / suite
    if suite == 'dict':
        sys.path.insert(0, str(ROOT / 'test/ui_screens'))
        from fixtures import prepare_base
        prepare_base(directory, 'reader-long-definition')
    else:
        from reader_sources import observe
        frozen = {name: (old / name).read_text() for name in files}
        old = directory / (suite + '-reference')
        old.mkdir()
        for name, code in observe(frozen).items():
            (old / name).write_text(code)
        files = observe(files)
    current = directory / suite
    current.mkdir()
    for name, code in files.items():
        (current / name).write_text(code)
    if suite == 'reader':
        from reader_sources import popup_probes
        popup_objects = popup_probes(directory)
        faults = [*faults, 'double-publish', 'swap-blocks']
    if suite == 'dict':
        old = shutil.copytree(old, directory / 'dict-reference')
        for tree in (old, current):
            native = tree / 'native.inc'
            code = native.read_text()
            allocation = '::operator new(bytes, std::nothrow)'
            assert code.count(allocation) == 1
            reserve = 'bool HtmlPages::reserve(size_t limit) {'
            assert code.count(reserve) == 1
            code = code.replace(reserve, reserve + ' if (batchActive) printf("reserve %zu\\n", limit);')
            native.write_text(code.replace(allocation, 'pageBlock(bytes)'))
            handles = tree / 'DictHtmlPages.h'
            code = handles.read_text()
            clear = 'void clear() {'
            assert code.count(clear) == 1
            handles.write_text(code.replace(clear, clear + ' if (batchActive) printf("clear %zu\\n", count);'))
            header = tree / 'DictionaryBuffer.h'
            body = header.read_text()
            field = 'std::unique_ptr<char[]> bytes;'
            assert body.count(field) == 1
            header.write_text(body.replace(field, 'std::unique_ptr<char[], DefinitionRelease> bytes;'))
    for side, source in [('old', old), ('new', current)]:
        binary = directory / side
        live = popup_objects if suite == 'reader' and side == 'new' else []
        args = [*cxx_command(), *live, '-std=c++20', '-O1', '-UNDEBUG', *(['-fsanitize=address'] if suite == 'dict' else []),
                '-fno-omit-frame-pointer', '-I', source, '-I', HERE / suite,
                '-I', ROOT / 'rust/crates/xp-ffi/include', HERE / suite / 'Trace.cpp',
                *(registry.build(directory, source, side, archive) if suite == 'dict' else []),
                *([directory / 'layout.o'] if suite == 'reader' and side == 'new' else []),
                *flags, '-o', binary]
        subprocess.run(args, check=True)
        with (directory / f'{side}.txt').open('wb') as out:
            subprocess.run([binary], stdout=out, check=True, cwd=directory)
    reference = directory / 'old.txt'
    diff = compare(reference, directory / 'new.txt')
    if diff:
        raise SystemExit(diff)
    with reference.open('rb') as f:
        cases = sum(x.startswith(b'case ') for x in f)
    assert cases
    print(f'{suite}: {cases} cases, {reference.stat().st_size} transcript bytes equal')
    for fault in faults:
        result = directory / 'fault.txt'
        with result.open('wb') as out:
            subprocess.run([binary, fault], stdout=out, check=True, cwd=directory)
        diff = compare(reference, result)
        if not diff:
            raise SystemExit(f'survived: {fault}')
        print(f'rejected {fault}: {diff}')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('suite', choices=['dict', 'reader'])
    parser.add_argument('--archive', type=Path)
    parser.add_argument('--build', type=Path, required=True)
    args = parser.parse_args()
    args.build.mkdir(parents=True, exist_ok=True)
    env = os.environ
    env['TZ'] = 'UTC'
    if args.suite == 'dict':
        env['ASAN_OPTIONS'] = 'detect_leaks=0'
    with tempfile.TemporaryDirectory(dir=args.build) as tmp:
        directory = Path(tmp)
        if args.suite == 'reader':
            import reader_sources
            if not args.archive:
                parser.error('reader requires an app-test,sd-font-catalog --archive')
            sdk = ROOT / 'freeink-sdk/libs/ui/FreeInkUI'
            reader_sources.layout_probe(directory, args.archive.absolute().parent / 'deps')
            run(directory, 'reader', reader_sources.candidate(), [
                '-I', sdk / 'include', sdk / 'src/FreeInkUI.cpp',
                *rust_link_flags(str(args.archive))],
                ['header', 'installed', 'skip-refresh', 'extra-refresh', 'late-refresh',
                 'shift', 'viewport', 'early', 'missing-dismiss', 'extra-input'])
            deps = args.archive.absolute().parent / 'deps'
            core = max(deps.glob('libxp_core-*.rlib'), key=lambda path: path.stat().st_mtime)
            parser_lib = directory / 'manifest.a'
            subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Cpanic=abort',
                            '-Clto=fat', '-Copt-level=1', '-L', f'dependency={deps}',
                            '--extern', f'xp_core={core}', HERE / 'catalogue/manifest.rs',
                            '-o', parser_lib], check=True)
            run(directory, 'catalogue', reader_sources.catalogue_candidate(),
                ['-I', sdk / 'include', parser_lib],
                ['all', 'status', 'late-status', 'extra-clear', 'release-order'])
        if args.suite == 'dict':
            archive = args.archive
            if not archive:
                target = args.build / 'notes-host'
                subprocess.run(['cargo', 'build', '--manifest-path', ROOT / 'rust/Cargo.toml',
                                '--target-dir', target, '-p', 'xp-ffi', '--features',
                                'notes-test,sd-font-catalog', '--release', '--locked'],
                               check=True, env={**env, 'RUSTC_BOOTSTRAP': '1', 'CARGO_BUILD_JOBS': '3'})
                archive = target / 'release/libxp_ffi.a'
            run(directory, 'dict', dictionary(), [
                '-DXP_FFI_HOST_EXTERNAL_HEAP', '-I', ROOT / 'src/util', '-I', ROOT / 'src/vocabulary',
                '-I', ROOT / 'test/dictionary_engine/stubs', '-I', ROOT / 'lib/Utf8',
                *rust_link_flags(str(archive))], ['order', 'tie', 'capacity', 'renamed', 'selection', 'offset', 'truncate', 'clear', 'extra',
                                                    'release', 'replace', 'size', 'early-page', 'reserve-twice', 'swap-drops'], archive)


if __name__ == '__main__':
    main()
