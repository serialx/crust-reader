#!/usr/bin/env python3
"""Compare whole outboxes and file traces from native and mixed Rust/native events."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
p = argparse.ArgumentParser()
p.add_argument('--build', type=Path, required=True)
p.add_argument('--archive', type=Path, required=True)
p.add_argument('--json-include', type=Path, required=True)
p.add_argument('--baseline-source', type=Path, default=ROOT)
a = p.parse_args()
a.build.mkdir(parents=True, exist_ok=True)
for mode, source in [('native', a.baseline_source), ('mixed', ROOT)]:
    names = ('PluginEventIo', 'PluginHttpIo') if source.resolve() == ROOT else (
        'PluginEvents', 'PluginHttp', 'PluginLocations')
    cmd = [sys.executable, ROOT / 'test/host_cxx.py', 'c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-O2', '-fsanitize=address',
           '-fno-omit-frame-pointer', '-I'+str(HERE/'stubs'), '-I'+str(ROOT/'src'),
           '-I'+str(ROOT/'rust/crates/xp-ffi/include'), '-I'+str(a.json_include),
           '-I'+str(ROOT/'lib/HttpHeader'), str(HERE/'reader_events.cpp'),
           str(HERE/'HttpGuardLeaves.cpp'), str(ROOT/'test/cmake/xp_ffi_host.cpp'),
           *[str(source/'src/util'/f'{name}.cpp') for name in names],
           str(a.archive)]
    if source.resolve() == ROOT:
        cmd.extend([str(HERE/'scan/Refresh.cpp'), str(HERE/'scan/Locations.cpp')])
    if mode == 'native':
        cmd.append('-DPLUGIN_READER_NATIVE_ONLY')
    cmd.extend(['-o', str(a.build/mode)])
    subprocess.run(cmd, check=True)
for scenario in range(15):
    outputs = []
    for mode in ['native', 'mixed']:
        output = subprocess.check_output([str(a.build/mode), str(scenario)])
        (a.build/f'{mode}-{scenario}.txt').write_bytes(output)
        outputs.append(output)
    assert outputs[0] == outputs[1], f'outbox/file trace changed in scenario {scenario}'
    if scenario >= 9:
        requests = [line.split(b'/')[-2:] for line in outputs[1].splitlines() if line.startswith(b'begin ')]
        queued = [0, 1, 3, 6, 6, 6][scenario - 9]
        consumed = [0, 1, 3, 4, 1, 1][scenario - 9]
        expected = [[str(i).encode(), b'123'] for i in range(consumed + (scenario == 14))]
        if queued < 4:
            expected.append([b'72', b'1734212345'])
        assert requests == expected, (scenario, requests)
        lines = [line for line in outputs[1].splitlines() if line.startswith(b'FILE /plugins/p0/events.jsonl ')]
        if queued < 4:
            assert not lines
        else:
            suffix = [json.loads(row) for row in bytes.fromhex(lines[0].split()[-1].decode()).splitlines()]
            assert [row['id'] for row in suffix[:-1]] == [f'seed-{i}' for i in range(consumed, queued)]
            assert suffix[-1]['e'] == 'sleep.enter' and suffix[-1]['vars']['percent'] == '72'
    if scenario == 8:
        line = next(line for line in outputs[1].splitlines() if line.startswith(b'FILE /plugins/p0/events.jsonl '))
        events = [json.loads(item)['e'] for item in bytes.fromhex(line.split()[-1].decode()).splitlines()]
        assert events == ['reader.exit', 'sleep.enter'] * 2
print('reader events: 15 native/mixed pairs, exact outbox bytes and file traces passed')
