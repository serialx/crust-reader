#!/usr/bin/env python3
"""Freeze/replay actual OTA C++ facades with deterministic platform leaves."""
import argparse
import difflib
import gzip
import json
from pathlib import Path
import shutil
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
p = argparse.ArgumentParser()
p.add_argument('--build', type=Path, required=True)
p.add_argument('--source', type=Path, default=ROOT)
p.add_argument('--archive', type=Path, required=True)
p.add_argument('--record', action='store_true')
p.add_argument('--usb', action='store_true')
a = p.parse_args()
a.build.mkdir(parents=True, exist_ok=True)
sources = [HERE/'oracle.cpp', ROOT/'test/cmake/xp_ffi_host.cpp']
legacy = ROOT / 'test/release_json_parser/legacy'
if 'ReleaseJsonParser.h' in (a.source/'src/network/OtaUpdater.cpp').read_text():
    sources += [legacy/'ReleaseJsonParser.cpp', ROOT/'freeink-sdk/libs/network/JsonSax/src/StreamingJsonParser.cpp']
for name in ('OtaUpdater', 'OtaBootSwitch', 'FirmwareBoardTag'):
    dest = a.build/(name+'.cpp')
    shutil.copyfile(a.source/'src/network'/(name+'.cpp'), dest)
    sources.append(dest)
cmd = ['c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-O2', '-DCROSSPOINT_VERSION=oracle::currentVersion.c_str()']
if not (a.source / 'rust/crates/xp-ffi/include/xp_firmware_update.h').exists():
    cmd.append('-DORACLE_NATIVE_UPDATE_DRIVER')
# Original exports expose the complete switch instead of borrowing boot leaves.
if not a.usb and 'bool switchTo(' in (a.source / 'src/network/OtaBootSwitch.h').read_text():
    cmd.append('-DORACLE_NATIVE_BOOT_SWITCH')
for path in (HERE/'stubs', a.source/'src/network', a.source/'rust/crates/xp-ffi/include', legacy, ROOT/'freeink-sdk/libs/network/JsonSax/include', ROOT/'rust/crates/xp-ffi/include'):
    cmd.append('-I'+str(path))
if a.usb:
    sources = [HERE/'usb.cpp', a.source/'src/platform/UsbSerialJtagHandoff.cpp', ROOT/'test/cmake/xp_ffi_host.cpp']
    cmd += ['-I'+str(a.source/'src/platform'), '-DARDUINO_ARCH_ESP32=1', '-DCONFIG_IDF_TARGET_ESP32S3=1', '-DFREEINK_CAP_USB_MSC=1']
exe = a.build/'oracle'
subprocess.run(cmd+[str(s) for s in sources]+[str(a.archive), '-o', str(exe)], check=True)
result = subprocess.check_output([str(exe)])
for mode, count in (() if a.usb else (("install-power", 20), ("boot-power", 8))):
    for cut in range(count):
        result += f"CASE {mode}-{cut}\n".encode() + subprocess.check_output([str(exe),mode,str(cut)])
(a.build/'actual.txt').write_bytes(result)
golden = HERE/('usb-golden.txt.gz' if a.usb else 'golden.txt.gz')
if a.record:
    golden.write_bytes(gzip.compress(result, mtime=0))
else:
    expected = gzip.decompress(golden.read_bytes())
    if expected != result:
        print(''.join(difflib.unified_diff(expected.decode().splitlines(True), result.decode().splitlines(True)))[:16000])
        raise SystemExit('OTA oracle differs')
print('OTA oracle:', result.count(b'CASE '), 'cases passed')

# Compare release diagnostics and selection at the actual network facade,
# including the point where the tag changes the filename to match.
if not a.usb and not a.record:
    tag = '2.1.0-crust.1'
    match = dict(name=f'crust-{tag}-x3-x4.bin', size=96, browser_download_url='https://fw')
    release = dict(tag_name=tag, assets=[match])
    data = json.dumps(release)
    documents = [data[:i] for i in range(len(data)+1)]
    documents += [json.dumps(obj) for obj in (
        {}, dict(assets=[match], tag_name=tag), [release]*10000,
        dict(release, assets=[match]*10000 + [dict(match, size=17, browser_download_url='last')]),
        dict(release, assets=[dict(match, name='x'*8192), match]))]
    for value in (None, False, 0, -1, 'x'*48, 'x'*2048, {}, [], 'a\x00b'):
        for key in ('name', 'size', 'browser_download_url'):
            documents.append(json.dumps(dict(release, assets=[dict(match, **{key: value})])))
        documents.extend([json.dumps(dict(release, tag_name=value)), json.dumps(dict(release, assets=value))])
    for size in (-2147483649, -2147483648, -1, 0, 2147483647, 2147483648, 4294967295,
                 4294967296, 2**64 - 1, 2**64, -2**64):
        documents.append(json.dumps(dict(release, assets=[dict(match, size=size)])))
    assets = '"assets":[' + json.dumps(match) + ']}'
    documents += ['{"unknown":{"tag_name":"bad","assets":[{}]},"tag_name":"' + tag
                  + '","tag_name":"2.1.0-crust.3",' + assets,
                  '{"tag_name":"bad","tag_name":"' + tag + '",' + assets]
    # oracle.cpp cycles through chunk lengths 1..127, including split surrogate pairs.
    escaped = json.dumps(dict(release, assets=[dict(match, browser_download_url='https://fw/🙂글')]))
    documents += [escaped] * 127
    payload = ('\n'.join(documents)+'\n').encode()
    original = gzip.decompress((HERE/'releases.txt.gz').read_bytes())
    current = subprocess.check_output([exe, 'manifests'], input=payload)
    if current != original or current.count(b'CASE ') != len(documents):
        raise SystemExit('release selection or messages differ')
    for before, after in [(b'Firmware URL: https://fw', b'Firmware URL: wrong'),
                          (b'result 0 newer 1', b'result 5 newer 1')]:
        if current.replace(before, after, 1) == original:
            raise SystemExit('missed planted release fault')
    print('Release diagnostics:', len(documents), 'cases passed')
