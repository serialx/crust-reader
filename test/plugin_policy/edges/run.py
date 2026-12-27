"""Check the frozen event, README and font family operations in order."""
import argparse
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]


FFI = ROOT / 'rust/crates/xp-ffi/src'


def section(path, start, end):
    body = path.read_text()
    return body[body.index(start):body.index(end, body.index(start))]


def candidate(out):
    source = ROOT / 'src'
    catalog = source / 'activities/plugins/PluginPhysical.cpp'
    native = section(source / 'util/PluginEventIo.cpp', 'namespace {\nstruct Outbox', '#endif')
    native += 'namespace {\n' + section(catalog, 'std::string text(', '#ifndef ARDUINO')
    native += section(catalog, 'struct ReadmeTitle', '#endif')
    native += 'extern "C" ' + section(source / 'network/WebPhysical.cpp', 'bool xp_web_forget_family',
                                    'XpWebText xp_web_manifest')
    # Both generations are linked in the test. Keep their open ABIs separate.
    (out / 'observed.inc').write_text(native.replace('xp_native_plugin_metadata', 'candidate_open'))
    for module in ['document.rs', 'outbox.rs']:
        text = (FFI / 'plugin' / module).read_text()
        (out / module).write_text(text.replace('xp_native_plugin_metadata', 'candidate_open'))
    family = section(FFI / 'web/server/device.rs', 'fn remove_family(', 'pub(super) unsafe fn font_owner')
    (out / 'family.rs').write_text(family.replace('#[cfg(target_os = "none")]', '').replace(
        '#[cfg(target_os="none")]', ''))
    log = FFI / 'net_log.rs'
    (out / 'log.rs').write_text(section(log, 'macro_rules! line', 'const ERR:') +
                                log.read_text()[log.read_text().index('pub(crate) fn document_oom('):])
    (out / 'observer.rs').write_bytes((HERE / 'observer.rs.in').read_bytes())
    subprocess.run(['rustc', '--edition=2021', '--crate-type=lib', '--emit=obj', '-Cpanic=abort',
                    '-O', out / 'observer.rs', '-o', out / 'observer.o'], check=True)
    return ['-DCANDIDATE', out / 'observer.o']


def build(a, rust):
    out = a.build
    out.mkdir(parents=True, exist_ok=True)
    transfer = (ROOT / 'src/activities/reader/DefinitionPayload.h').read_text()
    (out / 'transfer.inc').write_text('struct XpAppText;\n' + transfer[
        transfer.index('struct XpDefinitionNativeTransfer {'):transfer.index('// Native construction')])
    sizes = (ROOT / 'src/ReaderFontSizes.h').read_text()
    (out / 'sizes.inc').write_text('#include <vector>\n' + sizes[sizes.index('inline uint8_t snapToNearestPointSize'):])
    native = (HERE / 'Native.inc').read_text().replace('#include "event.inc"', (HERE / 'event.inc').read_text())
    for inc in ('title.inc', 'readme.inc'):
        native = native.replace(f'#include "{inc}"', (HERE / inc).read_text())
    (out / 'observed.inc').write_text(native.replace('if (!path) {', 'if (!path) { record("release metadata");'))
    extra = candidate(out) if rust else []
    subprocess.run(['c++', *extra, '-std=c++20', '-UNDEBUG', '-O1', '-DXP_SD_FONT_CATALOG',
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
    compare(build(args, False), None)
    compare(build(args, True), args.fault)
