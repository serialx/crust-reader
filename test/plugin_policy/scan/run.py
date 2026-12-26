"""Compare the native discovery and refresh order with the frozen NETD transcript."""
import argparse
import gzip
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FFI = ROOT / 'rust/crates/xp-ffi/src'


def part(source, start, stop):
    pos = source.index(start)
    return source[pos:source.index(stop, pos)]


def native():
    src = ROOT / 'src'
    events = (src / 'util/PluginEventIo.cpp').read_text()
    web = (src / 'network/WebPhysical.cpp').read_text()
    settings = (src / 'activities/settings/SettingsActivity.cpp').read_text()
    return '\n'.join([
        part((src / 'util/PluginLocationIo.cpp').read_text(), 'namespace PluginLocations {',
             '}  // namespace PluginLocations') + '}',
        part(events, 'namespace {\n\nXpPluginSpan span', 'std::string outboxPath') + '}',
        part(events, 'namespace pluginevents {', 'bool anySubscriber(') + '}',
        'namespace web {',
        part(web, 'XpWebText span(const std::string&', '\n'),
        part(web, 'struct PluginScanStorage', '}  // namespace'),
        'extern "C" {',
        part(web, 'bool xp_web_plugins_enabled()', '\n'),
        part(web, 'void* xp_web_plugins_new()', 'XpWebText xp_web_manifest('),
        '}}',
        'extern "C" {',
        part((src / 'SettingsBoard.cpp').read_text(), 'void xp_settings_plugins_begin(', 'namespace {'),
        part(settings, 'size_t xp_settings_finish_scan(', 'void xp_settings_release_plugins(')
        + part(settings, 'void xp_settings_release_plugins(', '\n'), '}',
    ])


def readers():
    device = (FFI / 'web/server/device.rs').read_text()
    return {
        'scan.rs': (FFI / 'settings/scan.rs').read_text(),
        'subscriptions.rs': (FFI / 'app/settings/section/subscriptions.rs').read_text(),
        'entry.rs': part((FFI / 'web/plugins.rs').read_text(), '#[repr(C)]', '#[repr(C)]\n#[derive(Default)]'),
        'web.rs': part(device, 'unsafe extern "C" fn scan(', 'unsafe extern "C" fn find('),
        'session.rs': 'impl Context {\n' + part(
            device, '    pub(super) fn plugins(', '    pub(super) fn plugin_upload(') + '}',
    }


def observe(source):
    # Record the operations at the real source sites, without changing owners.
    assert source.count('entries.reserve(8);') == 2
    return source.replace('entries.reserve(8);', 'entries.reserve(8); record("reserve 8");').replace(
        'std::string{}.swap(static_cast<SubscriptionContext*>(p)->raw);',
        'std::string{}.swap(static_cast<SubscriptionContext*>(p)->raw); record("release manifest");').replace(
        'return new (std::nothrow) PluginScanStorage;', 'return refuseHolder ? nullptr : new (std::nothrow) PluginScanStorage;')


def run(args):
    main = (ROOT / 'src/main.cpp').read_text()
    boot = part(main, 'ButtonNavigator::setMappedInputManager(mappedInputManager);', 'if (halClock.localTime(rtcLocal))')
    assert boot.count('pluginevents::refreshSubscriptions();') == 1
    out = args.build.resolve()
    out.mkdir(parents=True, exist_ok=True)
    original = native()
    frozen = HERE / 'native.inc'
    if not args.record and original != frozen.read_text().removesuffix('\n'):
        raise SystemExit('Native scan changed since the freeze')
    source = observe(original)
    rust = readers()
    if args.fault == 'close':
        first = 'c.entry = HalFile{};\n              c.root = HalFile{};'
        assert first in source
        source = source.replace(first, 'c.root = HalFile{}; c.entry = HalFile{};')
    elif args.fault == 'sample':
        rust['web.rs'] = rust['web.rs'].replace('    xp_web_scan_sample(context(p).physical, i, out);',
                                               '    xp_web_scan_sample(context(p).physical, i, out);\n' * 2)
    (out / 'observed.inc').write_text(source)
    for name, value in rust.items():
        (out / name).write_text(value)
    (out / 'observer.rs').write_text((HERE / 'observer.rs.in').read_text())
    subprocess.run(['rustc', '--edition=2021', '--crate-type=lib', '--emit=obj', '-Cpanic=abort', '-O',
                    out / 'observer.rs', '-o', out / 'observer.o'], check=True)
    subprocess.run(['c++', '-std=c++20', '-O1', '-UNDEBUG', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_EXTERNAL_HEAP',
                    '-I' + str(out), '-I' + str(ROOT / 'src/util'), '-I' + str(FFI.parent / 'include'),
                    HERE / 'Driver.cpp', out / 'observer.o', ROOT / 'test/cmake/xp_ffi_host.cpp', args.archive,
                    '-o', out / 'observer'], check=True)
    actual = subprocess.check_output([out / 'observer'])
    if args.fault in ('release', 'clock'):
        # Plant an order change in recorded observations. The manifest
        # itself is never retained past the real release.
        rows = actual.splitlines(keepends=True)
        needle, prior = ((b'subscribes mask', b'release manifest\n') if args.fault == 'release'
                         else (b'time', b'nonce\n'))
        i = next(i for i in range(1, len(rows)) if needle in rows[i])
        assert rows[i - 1] == prior
        rows[i - 1], rows[i] = rows[i], rows[i - 1]
        actual = b''.join(rows)
    assert b'reserve 8\n' in actual and b'release manifest\n' in actual
    assert b'reply 503 ' in actual and b'refused ' in actual
    golden = HERE / 'order.txt.gz'
    if args.record:
        assert not args.fault
        frozen.write_text(original + '\n')
        golden.write_bytes(gzip.compress(actual, mtime=0))
        return
    expected = gzip.decompress(golden.read_bytes())
    if actual != expected:
        before, after = expected.splitlines(), actual.splitlines()
        first = next((i for i, pair in enumerate(zip(before, after)) if pair[0] != pair[1]), min(len(before), len(after)))
        raise SystemExit(f'plugin scan transcript differs at record {first + 1}: '
                         f'{before[first:first+1]} vs {after[first:first+1]}')
    print(f"{len(actual.splitlines())} ordered records, {actual.count(b'case ')} cases, "
          f"{actual.count(b'refused ')} allocation refusals")


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, required=True)
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--fault', choices=['close', 'sample', 'release', 'clock'])
    parser.add_argument('--record', action='store_true')
    run(parser.parse_args())
