"""Compile the J5D reference and current native owners in separate host processes."""
import argparse
import os
from itertools import zip_longest
from pathlib import Path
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


def run(directory, suite, files, flags, faults, archive):
    old = HERE / 'frozen' / suite
    if suite == 'dict':
        sys.path.insert(0, str(ROOT / 'test/ui_screens'))
        from fixtures import prepare_base
        prepare_base(directory, 'reader-long-definition')
    current = directory / suite
    current.mkdir()
    for name, code in files.items():
        (current / name).write_text(code)
    for side, source in [('old', old), ('new', current)]:
        binary = directory / side
        args = [*cxx_command(), '-std=c++20', '-O1', '-UNDEBUG', '-fsanitize=address',
                '-fno-omit-frame-pointer', '-I', source, '-I', HERE / suite,
                '-I', ROOT / 'rust/crates/xp-ffi/include', HERE / suite / 'Trace.cpp',
                *registry.build(directory, source, side, archive), *flags, '-o', binary]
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

    if suite == 'dict':
        for fault, marker in [('stale', b'heap-use-after-free'), ('twice', b'double-free')]:
            probe = subprocess.run([binary, fault], cwd=directory, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.PIPE, env={**os.environ, 'ASAN_OPTIONS':
                                   os.environ['ASAN_OPTIONS'] + ':abort_on_error=0:symbolize=0'})
            if not probe.returncode or marker not in probe.stderr:
                raise SystemExit(f'{fault}: expected ASan {marker!r}, got {probe.stderr[:400]!r}')
            print(f'rejected {fault}: ASan {marker.decode()}')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('suite', choices=['dict'])
    parser.add_argument('--archive', type=Path)
    parser.add_argument('--build', type=Path, required=True)
    args = parser.parse_args()
    args.build.mkdir(parents=True, exist_ok=True)
    env = os.environ
    env['TZ'] = 'UTC'
    env['ASAN_OPTIONS'] = 'detect_leaks=0:max_free_fill_size=262144:free_fill_byte=221:quarantine_size_mb=32'
    with tempfile.TemporaryDirectory(dir=args.build) as tmp:
        directory = Path(tmp)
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
                                                    'release', 'replace', 'size'], archive)


if __name__ == '__main__':
    main()
