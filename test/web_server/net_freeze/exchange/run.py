"""Compile live SDK adapters against deterministic loans, then compare operations."""
import argparse
from itertools import zip_longest
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]


def part(text, start, end):
    at = text.index(start)
    return text[at:text.index(end, at)]


def physical():
    plugin = (ROOT / 'src/util/PluginHttpIo.cpp').read_text()
    web = (ROOT / 'src/network/WebPhysical.cpp').read_text()
    return '\n'.join([
        part(plugin, 'namespace {', 'bool prepareRequest('),
        '#define ARDUINO 1',
        part(plugin, 'namespace {\n// The SDK borrows', '// Only the SDK'),
        part(plugin, 'bool xp_event_prepare(', 'void xp_plugin_catalog_prepare('),
        '}  // namespace pluginhttp',
        'namespace web {',
        part(web, 'XpWebText span(', 'struct CryptoBuffers'),
        part(web, 'void xp_web_relay_prepare(', 'void xp_web_crypto_init('),
        part(web, 'void xp_web_fetch_prepare(', '}  // extern "C"'),
        '}  // namespace web',
    ])


def main():
    args = argparse.ArgumentParser()
    args.add_argument('--record', type=Path, help='write the baseline to a new file')
    args.add_argument('--faults', action='store_true')
    opts = args.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp)
        (out / 'live.inc').write_text(physical())
        exe = out / 'run'
        subprocess.run(['c++', '-std=c++20', '-Wall', '-Wextra', '-Werror', '-I', out,
                        '-I', ROOT / 'rust/crates/xp-ffi/include', HERE / 'Probe.cpp', '-o', exe], check=True)
        rows = subprocess.check_output([exe]).splitlines(keepends=True)
    if opts.record:
        with opts.record.open('xb') as f:
            f.writelines(rows)
    expected = (HERE / 'exchange.golden').read_bytes().splitlines(keepends=True)

    def difference(observed):
        return next((i for i, (a, b) in enumerate(zip_longest(expected, observed), 1) if a != b), None)

    at = difference(rows)
    if at:
        raise SystemExit(f'operation {at} differs')
    print(f'{len(rows)} ordered exchange and fetch observations matched')
    if opts.faults:
        for token in [b'connect', b'head ', b'flush', b'timeout 60000', b'rewind', b'tick 1']:
            i = next(i for i, item in enumerate(rows) if item.startswith(token))
            bad = rows.copy()
            bad[i:i+2] = reversed(bad[i:i+2])
            if difference(bad) != i+1:
                raise SystemExit(f'order change survived at {i+1}')
            print(f'order change rejected at {i+1}')


if __name__ == '__main__':
    main()
