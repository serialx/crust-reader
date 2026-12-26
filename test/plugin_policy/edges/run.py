"""Check the frozen event, README and font family operations in order."""
import argparse
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


def build(a):
    out = a.build
    out.mkdir(parents=True, exist_ok=True)
    transfer = (ROOT / 'src/activities/reader/DefinitionPayload.h').read_text()
    (out / 'transfer.inc').write_text('struct XpAppText;\n' + transfer[
        transfer.index('struct XpDefinitionNativeTransfer {'):transfer.index('// Native construction')])
    sizes = (ROOT / 'src/ReaderFontSizes.h').read_text()
    (out / 'sizes.inc').write_text('#include <vector>\n' + sizes[sizes.index('inline uint8_t snapToNearestPointSize'):])
    native = (HERE / 'Native.inc').read_text()
    (out / 'observed.inc').write_text(native.replace('if (!path) {', 'if (!path) { record("release metadata");'))
    subprocess.run(['c++', '-std=c++20', '-UNDEBUG', '-O1', '-DXP_SD_FONT_CATALOG',
                    '-I' + str(out), '-I' + str(ROOT / 'rust/crates/xp-ffi/include'),
                    '-I' + str(ROOT / 'lib/EpdFont'), HERE / 'Driver.cpp',
                    ROOT / 'test/cmake/xp_ffi_host.cpp', a.archive, '-o', out / 'edges'], check=True)
    return subprocess.check_output([out / 'edges']).splitlines()


def compare(rows, fault):
    if fault:
        # Exchange observations only. Never break an actual lifetime.
        before = {'event': b'flush', 'readme': b'popup ', 'family': b'remove /.fonts/'}[fault]
        i = next(i for i, row in enumerate(rows) if row.startswith(before))
        rows[i], rows[i+1] = rows[i+1], rows[i]
    expected = (HERE / 'order.txt').read_bytes().splitlines()
    for i, (old, new) in enumerate(zip(expected, rows, strict=True)):
        if old != new:
            raise SystemExit(f'operation {i} differs')
    print(len(rows), 'event, README and font operations match')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, required=True)
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--fault', choices=('event', 'readme', 'family'))
    args = parser.parse_args()
    compare(build(args), args.fault)
