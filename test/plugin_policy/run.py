#!/usr/bin/env python3
"""Replay plugin public interfaces against scripted platform leaves."""
import argparse
import gzip
import pathlib
import re
import subprocess
import sys

from http_helpers import helpers
from legacy import host_args

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
p = argparse.ArgumentParser()
p.add_argument('--build', type=pathlib.Path, required=True)
p.add_argument('--source', type=pathlib.Path, default=ROOT)
p.add_argument('--archive', type=pathlib.Path, required=True)
p.add_argument('--json-include', type=pathlib.Path, required=True,
               help="ArduinoJson 'src' directory provided by the CMake configuration")
p.add_argument('--record', action='store_true')
p.add_argument('--json-faults', action='store_true')
p.add_argument('--asan', action='store_true')
p.add_argument('--token-lifetime', action='store_true')
p.add_argument('--memory-baseline', type=pathlib.Path)
p.add_argument('--contract', action='store_true')
p.add_argument('--token-paths', action='store_true')
p.add_argument("--encoding", action="store_true")
p.add_argument("--metadata", action="store_true")
a = p.parse_args()
if not (a.json_include/'ArduinoJson.h').is_file():
    p.error(f"--json-include {a.json_include} has no ArduinoJson.h")
a.build.mkdir(parents=True, exist_ok=True)
cmd = [sys.executable, ROOT / 'test/host_cxx.py', 'c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-O2']
if a.source.resolve() == HERE / 'legacy':
    cmd += host_args()
includes = [HERE / 'stubs', a.source / 'src', ROOT / 'src', ROOT / 'rust/crates/xp-ffi/include', a.json_include]
driver = 'contract.cpp' if a.contract else 'token_paths.cpp' if a.token_paths else 'oracle.cpp'
cmd += [*(f'-I{path}' for path in includes), HERE / driver]
if not (a.contract or a.token_paths):
    cmd += ['-DXP_APP_TEST', '-I'+str(ROOT/'test/ui_runtime'), '-I'+str(ROOT/'test/sdfont_legacy/abi')]
if a.token_paths:
    cmd += ['-finstrument-functions', '-DXP_FFI_HOST_FAULT_INJECTION']
if a.token_lifetime:
    cmd += ['-DXP_CHAPTER_SINK_FAULT_INJECTION', '-DPLUGIN_TOKEN_LIFETIME', str(HERE/'allocation_probe.cpp')]
if a.asan:
    cmd += ['-fsanitize=address', '-fno-omit-frame-pointer', '-g']
if a.json_faults:
    cmd.extend(['-DPLUGIN_JSON_FAULTS', '-DXP_FFI_HOST_FAULT_INJECTION'])
if not a.contract:
    names = ('PluginEvents', 'PluginHttp', 'PluginLocations')
    if a.source.resolve() == ROOT:
        names = ('PluginEventIo', 'PluginHttpIo')
        cmd.extend([str(helpers(a.build)), str(HERE/'scan/Refresh.cpp'), str(HERE/'scan/Locations.cpp')])
    cmd += [str(a.source / 'src/util' / f'{name}.cpp') for name in names]
    cmd += ['-I'+str(ROOT/'lib/HttpHeader'), str(HERE/'HttpGuardLeaves.cpp')]
cmd += [str(ROOT/'test/cmake/xp_ffi_host.cpp'), str(a.archive), '-o', str(a.build/'oracle')]
subprocess.run(cmd, check=True)
if a.token_paths:
    subprocess.run([str(a.build/'oracle')], check=True)
    print('plugin token paths: exact bytes and depth-independent call depth passed')
    raise SystemExit(0)
if a.contract:
    subprocess.run([str(a.build/'oracle')], check=True)
    print('plugin contract: event IDs/names/masks, implied connect, limits and rollback passed')
    raise SystemExit(0)
if a.encoding or a.metadata:
    subprocess.run([str(a.build / 'oracle'), '50' if a.encoding else '49'], check=True)
    raise SystemExit(0)
if not (a.json_faults or a.token_lifetime or a.record):
    for scenario in range(52, 57):
        subprocess.run([str(a.build / 'oracle'), str(scenario)], check=True)
cases = [(i, 0) for i in range(48)]
if a.json_faults:
    subprocess.run([str(a.build / "oracle"), "51"], check=True)
    if a.source.resolve() == ROOT:
        subprocess.run([str(a.build / "oracle"), "59"], check=True)
        subprocess.run([str(a.build / "oracle"), "60"], check=True)
    cases += [(i, fault) for i in (0,7,16,22,23,29,40,43) for fault in range(1,113)]
if a.token_lifetime:
    cases = [(48, 0)]
traces = []
metrics = []
for i, fault in cases:
    result = subprocess.check_output([str(a.build/'oracle'), str(i), str(fault)])
    lines = result.splitlines(keepends=True)
    metrics += [f"CASE {i} FAULT {fault} ".encode() + line for line in lines if line.startswith(b'MEM ')]
    traces.append(f"CASE {i} FAULT {fault}\n".encode() + b''.join(line for line in lines if not line.startswith(b'MEM ')))
actual = b''.join(traces)
(a.build/'actual.txt').write_bytes(actual)
(a.build/'memory.txt').write_bytes(b''.join(metrics))
golden = HERE/('json-fault-golden.txt.gz' if a.json_faults else 'golden.txt.gz')
if a.token_lifetime:
    memory = b''.join(metrics).decode()
    print(memory, end='')
    if not a.record:
        assert int(re.search(r'toast_large=(\d+)', memory)[1]) == 3, 'duplicate token retained through toast'
    if a.memory_baseline:
        assert actual == (a.memory_baseline/'actual.txt').read_bytes(), 'token/retry/toast bytes changed'
        before = (a.memory_baseline/'memory.txt').read_text()
        for field in ('toast_peak', 'toast_live'):
            delta = int(re.search(field+r'=(\d+)', before)[1]) - int(re.search(field+r'=(\d+)', memory)[1])
            assert delta >= 8174, f'{field}: duplicate token was not released'
            print(f'{field} reduction: {delta} bytes')
elif a.record:
    golden.write_bytes(gzip.compress(actual,mtime=0))
else:
    # The upstream atomic token writer keeps the old file on failed saves.
    # Overlay only those cases, preserving the historical DOM fault reference.
    pattern = rb'^CASE (\d+) FAULT 0\n(.*?)(?=^CASE |\Z)'
    baseline = {}
    for filename in ('golden.txt.gz', 'network-changes.txt.gz'):
        data = gzip.decompress((HERE / filename).read_bytes())
        baseline.update({int(i): body for i, body in re.findall(pattern, data, re.M | re.S)})
    assert set(baseline) == set(range(48))
    expected = b''.join(f"CASE {i} FAULT {fault}\n".encode() + baseline[i] for i, fault in cases)
    if a.json_faults:
        assert all(b'json_attempts=0 ' in row for row in metrics)
    if expected != actual:
        print('Trace mismatch (request and file contents withheld)')
        raise SystemExit('plugin oracle differs')
print(f'plugin policy: {len(cases)} cases passed')
