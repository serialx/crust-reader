"""Compare the J5G and Rust discovery paths, including each allocation refusal."""
import argparse
import gzip
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FFI = ROOT / 'rust/crates/xp-ffi/src'


def observe(source):
    # Record at the actual operation, without changing ownership.
    assert source.count('entries.reserve(8);') == 2
    return source.replace('entries.reserve(8);', 'entries.reserve(8); record("reserve 8");').replace(
        'std::string{}.swap(static_cast<SubscriptionContext*>(p)->raw);',
        'std::string{}.swap(static_cast<SubscriptionContext*>(p)->raw); record("release manifest");').replace(
        'return new (std::nothrow) PluginScanStorage;', 'return refuseHolder ? nullptr : new (std::nothrow) PluginScanStorage;')


def run(args, rust):
    out = args.build.resolve()
    out.mkdir(parents=True, exist_ok=True)
    binary = out / ('owner' if rust else 'reference')
    extra = ['-DRUST_SCAN']
    if not rust:
        (out / 'observed.inc').write_text(observe((HERE / 'native.inc').read_text()))
        subprocess.run(['rustc', '--edition=2021', '--crate-type=lib', '--crate-name=observer', '--emit=obj',
                        '-Cpanic=abort', '-O', HERE / 'observer.rs.in', '-o', out / 'observer.o'], check=True)
        extra = [out / 'observer.o']
    subprocess.run(['c++', '-std=c++20', '-O1', '-UNDEBUG', '-DXP_SD_FONT_CATALOG', '-DXP_FFI_HOST_EXTERNAL_HEAP',
                    '-I' + str(out), '-I' + str(ROOT / 'src/util'), '-I' + str(FFI.parent / 'include'),
                    HERE / 'Driver.cpp', *extra, ROOT / 'test/cmake/xp_ffi_host.cpp', args.archive,
                    '-o', binary], check=True)
    return subprocess.check_output([binary])


def plant(rows, fault):
    # Only change order in recorded observations, never object lifetimes.
    if fault == 'sample':
        i = next(i for i, row in enumerate(rows) if row.startswith(b'web '))
        assert b'.installing' in rows[i - 1]
        rows.insert(i, rows[i - 1])
    elif fault == 'close':
        i = next(i for i, row in enumerate(rows) if row == b'close 0 0' and rows[i + 1] == b'close 0 -1')
        rows[i], rows[i+1] = rows[i+1], rows[i]
    elif fault:
        needle, prior = ((b'subscribes mask', b'release manifest') if fault == 'release' else (b'time', b'nonce'))
        i = next(i for i, row in enumerate(rows) if needle in row)
        assert rows[i - 1] == prior
        rows[i - 1], rows[i] = rows[i], rows[i - 1]


def cases(rows):
    """Group each fault series with its clean run. Check the refusal ordinals before comparing operations."""
    groups = []
    for line in rows:
        if line.startswith(b'case '):
            _, flow, enabled, index = line.split()
            fault = int(index)
            if not fault:
                groups.append([])
            group = groups[-1]
            assert fault == len(group)
            trace = []
            group.append((flow, enabled, trace))
        elif line.startswith(b'end '):
            attempts = int(line.split()[1])
            if fault:
                assert attempts >= fault and trace.count(b'refused') == 1
            else:
                assert b'refused' not in trace
        elif line.startswith(b'refused '):
            assert int(line.split()[1]) == fault
            trace.append(b'refused')
        else:
            trace.append(line)
    return groups


def compare(reference, current):
    extra = 0
    for group_no, (old, new) in enumerate(zip(cases(reference), cases(current), strict=True)):
        # Native vector and string allocations were not fallible calls. The
        # new entry allocations add cases, never remove an old refusal.
        matched = 0
        for index, result in enumerate(new):
            if matched < len(old) and result == old[matched]:
                matched += 1
                continue
            if index == 0:
                raise SystemExit(f'ordered transcript differs in clean case {group_no}')
            flow, _, trace = result
            refusal = trace.index(b'refused')
            prior = trace[refusal - 1]
            assert prior == b'reserve 8' or b'/manifest.json ' in prior, (group_no, index)
            if prior != b'reserve 8':
                assert trace[refusal + 1].startswith(b'close ')
                assert trace[refusal + 2].endswith(b' -1')
            if flow == b'2':
                assert trace[-1].startswith(b'reply 503 ')
            elif flow == b'0':
                assert trace[refusal+1:] == new[0][2][1:]
            elif flow in (b'1', b'3'):
                assert not any(r.startswith(b'read ') for r in trace)
            else:
                assert flow == b'4' and not any(r.startswith(b'raw ') for r in trace)
            extra += 1
        assert matched == len(old), (group_no, matched, len(old))
    assert extra == 59, extra
    print(f'{len(reference)} frozen records, {len(current)} Rust records, {extra} additional refusals')


def check(args):
    main = (ROOT / 'src/main.cpp').read_text()
    start = main.index('ButtonNavigator::setMappedInputManager(mappedInputManager);')
    boot = main[start:main.index('if (halClock.localTime(rtcLocal))', start)]
    assert boot.count('xp_plugin_refresh(SETTINGS.pluginsEnabled);') == 1
    edits = (FFI / 'app/settings/section/edits.rs').read_text()
    assert 'crate::plugin::scan::refresh(live().get(at::pluginsEnabled) != 0)' in edits
    update = ''.join((FFI / 'app/settings/section.rs').read_text().split())
    assert 'crate::plugin::scan::refresh(crate::settings::table::record().get(xp_ui::settings::table::record::at::pluginsEnabled)!=0' in update
    assert 'list.web_entry(index)' in (FFI / 'web/plugins.rs').read_text()
    assert 'scan::installed,' in (FFI / 'settings/table.rs').read_text()
    frozen = gzip.decompress((HERE / 'order.txt.gz').read_bytes())
    if run(args, False) != frozen:
        raise SystemExit('native baseline differs from the frozen transcript')
    rows = run(args, True).splitlines()
    plant(rows, args.fault)
    compare(frozen.splitlines(), rows)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, required=True)
    parser.add_argument('--build', type=Path, required=True)
    parser.add_argument('--fault', choices=['close', 'sample', 'release', 'clock'])
    check(parser.parse_args())
