#!/usr/bin/env python3
"""Check ordered TXT and XTC results with one refused request at a time."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import cxx_command, rust_link_flags

GOLDEN = HERE / 'allocation-golden.json.gz'
REQUEST = re.compile(rb'^REQUEST (\d+) ([01])\n', re.MULTILINE)
REPORT = re.compile(rb'RESOURCE peak=(\d+) largest=(\d+) retained=(\d+)\nALLOC (\d+) (\d+)\n$')


def build(tmp, archive, name):
    if name == 'txt':
        includes = ['lib/Txt', 'lib/Memory', 'lib/FsHelpers', 'lib/Utf8',
                    'test/fs_helpers/stubs', 'test/chapter_html_slim_parser/stubs']
        sources = ['test/txt_to_html/StreamOracle.cpp', 'lib/Txt/TxtToHtml.cpp',
                   'lib/Utf8/Utf8.cpp', 'lib/FsHelpers/FsHelpers.cpp']
    else:
        includes = ['test/book_io/stubs', 'test/xtc_diff/stubs', 'lib/Xtc', 'lib/GfxRenderer']
        sources = ['test/book_io/XtcOracle.cpp', 'lib/Xtc/Xtc.cpp', 'lib/Xtc/Xtc/XtcParser.cpp',
                   'lib/Xtc/Xtc/RustXtcParser.cpp', 'lib/GfxRenderer/BitmapHelpers.cpp']
    exe = tmp / name
    subprocess.run([
        sys.executable, ROOT / 'test/host_cxx.py', *cxx_command(), '-std=c++20', '-O2', '-fno-assume-sane-operator-new', '-I', tmp,
        *['-I' + str(ROOT / path) for path in includes], *[ROOT / path for path in sources],
        '-DXP_FFI_HOST_EXTERNAL_HEAP', '-DXP_FFI_HOST_EXTERNAL_ASSETS', '-DXP_BOOK_ALLOCATION_TRACE',
        ROOT / 'test/assets_oracle/Allocation.cpp', *rust_link_flags(archive.absolute()), '-o', exe
    ], cwd=tmp, check=True)
    return exe


def observe(command, failure):
    env = dict(os.environ, ASSET_RESOURCES='1')
    env.pop('ASSET_FAIL_ALLOC', None)
    if failure is not None:
        env['ASSET_FAIL_ALLOC'] = str(failure)
    run = subprocess.run(command, env=env, capture_output=True, check=True)
    report = REPORT.search(run.stderr)
    if not report:
        raise SystemExit(f'Missing allocation report: {run.stderr[-200:]!r}')
    peak, largest, retained, count, live = map(int, report.groups())
    trace = run.stderr[:report.start()]
    requests = REQUEST.findall(trace)
    refused = [i for i, (_, denied) in enumerate(requests) if denied == b'1']
    if retained or live or not count or count != len(requests):
        raise SystemExit(f'Unbalanced or incomplete trace: {report.group()!r}')
    if refused != ([] if failure is None else [failure]):
        raise SystemExit(f'Expected refusal {failure}, saw {refused}')
    logs = REQUEST.sub(b'', trace)
    # Match booktest::displayPath for the host-dependent std::hash in diagnostics.
    logs = re.sub(rb'/cache/xtc_\d+/', b'/cache/xtc_key/', logs)
    # StreamOracle prints one result per input. XtcOracle prints one triple per image case.
    outcomes = re.findall(rb'\n(?:result|load|cover|thumb) ([01])\b', run.stdout)
    return dict(failure=failure, outcomes=b''.join(outcomes).decode(),
                sizes=[int(size) for size, _ in requests],
                peak=peak, largest=largest, retained=retained,
                stdout=hashlib.sha256(run.stdout).hexdigest(), logs=hashlib.sha256(logs).hexdigest())


def check_fixture(command, expected):
    name = command[-1].name
    rows = []

    def check(failure):
        actual = observe(command, failure)
        if expected is not None:
            if len(rows) >= len(expected):
                raise SystemExit(f'{name}: unexpected refusal {failure}')
            saved = expected[len(rows)]
            if actual != saved:
                fields = [k for k in actual if actual[k] != saved.get(k)]
                raise SystemExit(f'{name} refusal={failure}: changed {fields}')
        rows.append(actual)

    check(None)
    for index in range(len(rows[0]['sizes'])):
        check(index)
    if expected is not None and len(rows) != len(expected):
        raise SystemExit(f'{name}: missing refusal cases')
    print(f'{name}: ordinary run and {len(rows) - 1} individual refusals, zero retained bytes')
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    parser.add_argument('--capture', action='store_true')
    args = parser.parse_args()
    expected = {} if args.capture else json.loads(gzip.decompress(GOLDEN.read_bytes()))
    results = {}
    with tempfile.TemporaryDirectory(dir=Path.cwd()) as directory:
        tmp = Path(directory)
        (tmp / 'Logging.h').write_text('#pragma once\n#include <cstdio>\n' + ''.join(
            f'#define LOG_{level}(tag,fmt,...) std::fprintf(stderr,"{level} [%s] " fmt "\\n",tag __VA_OPT__(,) __VA_ARGS__)\n'
            for level in ['DBG', 'INF', 'ERR']))
        subprocess.run([sys.executable, ROOT / 'test/xtc_diff/generate.py', tmp], check=True,
                       stdout=subprocess.DEVNULL)
        txt = build(tmp, args.archive, 'txt')
        xtc = build(tmp, args.archive, 'xtc')
        commands = [[txt]] + [[xtc, tmp / f'synthetic-{depth}-16-17-0.xtc'] for depth in (1, 2)]
        for command in commands:
            fixture = command[-1]
            if not fixture.is_file():
                raise SystemExit(f'Missing fixture {fixture}')
            results[fixture.name] = check_fixture(command, None if args.capture else expected[fixture.name])
    if args.capture:
        GOLDEN.write_bytes(gzip.compress(json.dumps(results, indent=2).encode(), mtime=0))
    elif results != expected:
        raise SystemExit('Allocation fixture set changed')


if __name__ == '__main__':
    main()
