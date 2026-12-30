#!/usr/bin/env python3
"""Frozen original-engine outputs; source-root permits an out-of-tree differential run."""
import argparse
import difflib
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import rust_link_flags


sys.path.insert(0, str(ROOT / 'test/reader_children'))
from oracle_sources import native_text as reader_text
def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--build', type=Path, default=ROOT / 'build/dictionary-engine')
    parser.add_argument('--source-root', type=Path, default=ROOT)
    parser.add_argument('--probe', type=Path, help='Use the probe built by CMake')
    parser.add_argument('--emit-normalizer', action='store_true')
    parser.add_argument('--write-golden', action='store_true')
    parser.add_argument('--check-mutation', action='store_true')
    parser.add_argument('--availability', action='store_true')
    parser.add_argument('--compressed', action='store_true', help='check compressed lookup failure and retry')
    args = parser.parse_args()
    args.build.mkdir(parents=True, exist_ok=True)
    source = args.source_root
    registry = (source / 'src/util/DictionaryRegistry.h').read_text()
    lookup = [] if 'resolveBasePath(' in registry else ['-DXP_TEST_REGISTRY_LOOKUP']
    if 'void discover(' not in registry:
        lookup.append('-DXP_TEST_REGISTRY_DISCOVERY')
    if args.availability:
        activity = reader_text('src/activities/reader/ClipSelectionActivity.cpp')
        # Compile the archived entry path up to the first font/render operation.
        enter = activity.split('void ClipSelectionActivity::onEnter() {', 1)[1].split('  fontId = ', 1)[0]
        (args.build / 'SelectionEntry.inc').write_text(enter)
        binary = args.build / 'selection'
        subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', *lookup, '-I', str(HERE / 'stubs'),
                        '-I', str(source / 'src/util'), '-I', str(args.build), str(HERE / 'Selection.cpp'),
                        str(source / 'src/util/DictionaryRegistry.cpp'), *rust_link_flags(), '-o', binary], check=True)
        subprocess.run([binary], check=True)
        return 0
    if args.probe:
        if args.check_mutation:
            parser.error('--check-mutation needs its own build')
        return compare(args, args.probe)
    html = (source / 'src/util/DictHtmlPages.cpp').read_text()
    # Expose the production normalizer, excluding parser/layout dependencies.
    html = html[html.index('namespace {'):html.index('bool buildDictionaryHtmlPages(')]
    unit = '#include <HalStorage.h>\n#include <algorithm>\n#include <cctype>\n#include <cstring>\n#include <xp_ffi.h>\n' + html
    if (source / 'src/util/DictionaryIo.h').exists():
        unit = '#include \"DictionaryIo.h\"\n' + unit
    unit += '\nbool normalize(const std::string& html, HalFile& file) { return writeNormalizedXhtml(html, file); }\n'
    if 'XpDictionaryQuery' in (source / 'src/util/Dictionary.h').read_text():
        unit += '#include "Dictionary.h"\n#include "Direct.inc"\n'
        lookup.extend(['-I', str(HERE)])
    normalizer = args.build / 'Normalize.cpp'
    normalizer.write_text(unit)
    if args.emit_normalizer:
        return 0
    binary = args.build / 'probe'
    command = [os.environ.get('CXX', 'c++'), '-std=c++20', '-O2', *lookup, '-I', str(HERE / 'stubs'),
               '-I', str(source / 'src/util'), '-I', str(source / 'rust/crates/xp-ffi/include'), '-I', str(ROOT / 'lib/Utf8'), '-I', str(ROOT / 'lib/InflateReader'),
               str(HERE / 'Probe.cpp'), str(normalizer),
               *[str(source / f'src/util/{name}.cpp') for name in ('Dictionary', 'DictionaryRegistry', 'DictZip')],
               str(ROOT / 'lib/Epub/Epub/CjkBreaks.cpp'), str(ROOT / 'lib/Utf8/Utf8.cpp'),
               str(ROOT / 'lib/InflateReader/InflateReader.cpp'), *rust_link_flags(), '-o', str(binary)]
    command[command.index(str(ROOT / 'test/cmake/xp_ffi_host.cpp'))] = str(HERE / 'Requests.cpp')
    subprocess.run(command, check=True)
    return compare(args, binary, normalizer, command)


def compare(args, binary, normalizer=None, command=None):
    if not args.compressed:
        budget = subprocess.check_output([binary, '--budgets'])
        frozen = HERE / 'golden-budgets.txt'
        if args.write_golden:
            frozen.write_bytes(budget)
        assert frozen.read_bytes() == budget, budget
        # A suffix must be shorter than the word. The second trial for -ed
        # must not let the bare suffix resolve to an entry for 'e'.
        probes = subprocess.check_output([binary, '--short-stem'], text=True)
        hits = [line.split()[1:3] for line in probes.splitlines() if line.startswith('lookup ')]
        assert hits == [['e', '1'], ['ed', '0'], ['eed', '1']], hits
    run = [binary] + (['--compressed'] if args.compressed else [])
    result = subprocess.check_output(run)
    (args.build / 'actual.txt').write_bytes(result)
    golden = HERE / ('golden-compressed.txt' if args.compressed else 'golden.txt')
    if args.write_golden:
        golden.write_bytes(result)
    else:
        expected = golden.read_bytes()
        if result != expected:
            sys.stdout.writelines(difflib.unified_diff(expected.decode().splitlines(True), result.decode().splitlines(True), fromfile='golden', tofile='actual'))
            return 1
    if args.check_mutation and not args.compressed:
        original = normalizer.read_text()
        changed = original.replace('<html><body>', '<html><div>', 1)
        if changed == original:
            changed = original.replace('html.data()), html.size()', 'html.data()), 0', 1)
        assert changed != original
        normalizer.write_text(changed)
        subprocess.run(command, check=True)
        assert subprocess.check_output([binary]) != result, 'oracle accepted the deliberate normalization mutation'
        normalizer.write_text(original)
        subprocess.run(command, check=True)
        print('Deliberate one-line normalization mutation rejected')
    print(f'Dictionary engine oracle: {len(result.splitlines())} lines match')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
