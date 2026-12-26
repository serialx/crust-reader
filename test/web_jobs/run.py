#!/usr/bin/env python3
"""Compile the public C++ facades against scripted platform leaves, compare frozen traces."""
import argparse
import gzip
import pathlib
import subprocess

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
p = argparse.ArgumentParser()
p.add_argument('--build', type=pathlib.Path, required=True)
p.add_argument('--source', type=pathlib.Path, default=ROOT)
p.add_argument('--archive', type=pathlib.Path)
p.add_argument('--record', action='store_true')
p.add_argument('--dav', action='store_true')
p.add_argument('--dav-allocation', action='store_true')
p.add_argument('--system-policy', action='store_true')
p.add_argument('--lcp', action='store_true')
p.add_argument('--no-enroll-key', action='store_true')
p.add_argument('--json-include', type=pathlib.Path,
               help="ArduinoJson 'src' directory provided by the CMake configuration (--lcp only)")
a = p.parse_args()
if a.lcp and not a.json_include:
    p.error('--lcp needs --json-include (the ArduinoJson src directory from the CMake configuration)')
a.build.mkdir(parents=True, exist_ok=True)
# Retained SDK header copy; the current HTTP oracle uses Rust resume policy and scripted client leaves.
sdk = ROOT / 'freeink-sdk/libs/network/SecureNet/include/ResumableFetch.h'
(a.build / 'ResumableFetch.h').write_bytes(sdk.read_bytes())
sources = [HERE / 'oracle.cpp'] + [a.source / 'src/network' / (s + '.cpp') for s in ('FirmwareBoardTag', 'FirmwareFlasher', 'HttpDownloader')]
if a.dav or a.dav_allocation:
    sources = [HERE / ('dav_allocation.cpp' if a.dav_allocation else 'dav.cpp'), a.source / 'test/web_wire/legacy/src/network/WebDAVHandler.cpp']
if a.system_policy:
    sources = [HERE / 'system_item_policy.cpp', a.source / 'test/web_wire/legacy/src/network/WebDAVHandler.cpp']
if a.lcp:
    # The firmware enrols through the Rust OPDS browser since CL12c; the retired
    # native glue stays here as the frozen reference for older trees too.
    device = a.source/'src/network/LcpDevice.cpp'
    if not device.exists():
        device = HERE/'native/network/LcpDevice.cpp'
    sources = [HERE/'lcp.cpp', device, ROOT/'freeink-sdk/libs/network/JsonSax/src/StreamingJsonParser.cpp']
if not (a.dav or a.dav_allocation or a.system_policy or a.lcp):
    sources += [ROOT/'test/net_diagnostics/http_host.cpp', a.source/'src/network/HttpTransfer.cpp', a.source/'lib/HttpHeader/HttpText.cpp']
cmd = ['c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-O2', '-DCROSSPOINT_VERSION="oracle"', '-I'+str(HERE/'stubs'), '-I'+str(a.build), '-I'+str(a.source/'src'), '-I'+str(ROOT/'test/web_wire/legacy/src'), '-I'+str(ROOT/'rust/crates/xp-ffi/include')]
if not (a.source / 'rust/crates/xp-ffi/include/xp_firmware_update.h').exists():
    cmd.append('-DORACLE_NATIVE_UPDATE_DRIVER')
# Original exports expose the complete switch instead of borrowing boot leaves.
if not (a.dav or a.dav_allocation or a.system_policy or a.lcp):
    if 'bool switchTo(' in (a.source / 'src/network/OtaBootSwitch.h').read_text():
        cmd.append('-DORACLE_NATIVE_BOOT_SWITCH')
        cmd.insert(1, '-I' + str(a.source / 'rust/crates/xp-ffi/include'))
cmd.append('-I' + str(ROOT / 'lib/FsHelpers'))
cmd.append('-I' + str(a.source / 'lib/HttpHeader'))
if a.dav_allocation:
    cmd.append('-DORACLE_FALLIBLE_STRING')
if a.lcp:
    cmd += ['-I'+str(HERE/'native'), '-I'+str(ROOT/'lib/Serialization'), '-I'+str(a.json_include), '-I'+str(ROOT/'freeink-sdk/libs/network/JsonSax/include')]
    if not a.no_enroll_key:
        cmd += ['-DFREEINK_LCP_RELEASE_KEY="release"']
if a.archive:
    sources.append(ROOT/'test/cmake/xp_ffi_host.cpp')
cmd += [str(s) for s in sources]
if a.archive:
    cmd.append(str(a.archive))
exe = a.build/'oracle'
subprocess.run(cmd+['-o', str(exe)], check=True)
result = subprocess.check_output([str(exe)]) if not a.lcp else b''.join(b'CASE '+str(i).encode()+b'\n'+subprocess.check_output([str(exe),str(i)]) for i in range(18))
(a.build/'actual.txt').write_bytes(result)
if a.dav_allocation or a.system_policy:
    print(result.decode(), end='')
    raise SystemExit(0)
golden = HERE/('lcp-disabled-golden.txt.gz' if a.no_enroll_key else 'lcp-golden.txt.gz' if a.lcp else 'dav-golden.txt.gz' if a.dav else 'golden.txt.gz')
if a.record:
    golden.write_bytes(gzip.compress(result, mtime=0))
else:
    expected = gzip.decompress(golden.read_bytes())
    if a.dav:
        # Keep the original traces alongside the new PUT and COPY transactions.
        def cases(data):
            return {row.split(b'\n', 1)[0]: row for row in data.split(b'CASE ')[1:]}
        rows = cases(expected)
        rows.update(cases(gzip.decompress((HERE/'network-changes.txt.gz').read_bytes())))
        order = list(dict.fromkeys(k.split(b'-')[0] for k in rows))
        expected = b''.join(b'CASE ' + rows[k] for k in sorted(rows, key=lambda k: (
            order.index(k.split(b'-')[0]), int(k.split(b'-')[1]))))
    if expected != result:
        import difflib
        print(''.join(difflib.unified_diff(expected.decode().splitlines(True), result.decode().splitlines(True)))[:12000])
        raise SystemExit('web jobs oracle differs')
print('web jobs oracle:', result.count(b'CASE '), 'cases passed')
