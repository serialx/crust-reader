"""Run the actual SDK HTTP client over the loopback-only WiFiClient."""
from pathlib import Path
import argparse
import ssl
import subprocess
import sys

from legacy import host_args

here = Path(__file__).resolve().parent
root = here.parents[1]
host = root / 'test/tls_wire/host'
sys.path.insert(0, str(host.parent))
from server import exchange, reply

parser = argparse.ArgumentParser()
for name in ('reference', 'archive', 'build'):
    parser.add_argument('--' + name, type=Path, required=True)
args = parser.parse_args()
args.build.mkdir(parents=True, exist_ok=True)
sdk = root / 'freeink-sdk/libs/network/SecureNet'
arduino = args.build / 'Arduino.h'
arduino.write_text(f'#include "{host / "Arduino.h"}"\n')
# The plugin sets its own Authorization header. SDK Basic auth is never used.
(args.build / 'base64.h').write_text('''#pragma once
#include <string>
namespace base64 { inline std::string encode(const char*) { std::abort(); } }
''')
for name, source, archive in [('old', here / 'legacy', args.reference), ('new', root, args.archive)]:
    names = ('Events', 'Locations', 'Http') if name == 'old' else ('EventIo', 'HttpIo')
    include = [args.build, sdk / 'include', here / 'stubs', host, source / 'src', root / 'src',
               root / 'rust/crates/xp-ffi/include', root / 'lib/HttpHeader', root / 'test/sdfont_legacy/abi', root / 'test/ui_runtime']
    subprocess.run(['c++', '-std=c++20', '-O1', '-DXP_APP_TEST', '-DXP_SD_FONT_CATALOG',
                    *(host_args() if name == 'old' else [here / 'scan/Refresh.cpp', here / 'scan/Locations.cpp', here / 'EventObservers.cpp']),
                    *(f'-I{p}' for p in include), here / 'wire.cpp', here / 'HttpGuardLeaves.cpp',
                    root / 'test/cmake/xp_ffi_host.cpp', sdk / 'src/SecureClient.cpp',
                    *(source / f'src/util/Plugin{p}.cpp' for p in names),
                    archive, '-o', args.build / ('wire-' + name)], check=True)

mint = reply(body=b'{"access_token":"synthetic"}')
cases = [
    ([reply()], 'delivered'),
    ([reply(302, headers=b'Location: /elsewhere\r\n')], 'pending'),
    ([reply(401), mint, reply()], 'delivered'),
    ([reply(403), mint, reply(403)], 'pending'),
    ([reply(401), reply(body=b'{')], 'pending'),
    (['stall'], 'pending'),
]
for i, (script, expected) in enumerate(cases):
    try:
        old, new = [exchange(args.build / ('wire-' + version), 'event', 'http://127.0.0.1/', script,
                             ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER))[0] for version in ('old', 'new')]
    except Exception:
        raise SystemExit(f'loopback case {i} failed (wire withheld)') from None
    if old != new or len(new['requests']) != len(script) or new['result'] != expected:
        raise SystemExit(f'loopback case {i} differs')
    wire = new['requests'][0][2].encode('latin1')
    if not (wire.startswith(b'PUT /report?q=A%20%C3%A9 ') and b'X-Id: test-42' in wire
            and b'Authorization: Bearer ' in wire and wire.endswith('A é|57'.encode())):
        raise SystemExit(f'loopback case {i} missing request bytes')
print('6 SDK HTTP cases matched including redirect, refresh, retry and timeout')
