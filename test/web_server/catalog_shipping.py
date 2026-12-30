"""Run unchanged native web bridges with the shipping Rust SD catalog owner."""
import argparse
from pathlib import Path
import subprocess
import sys
from extract import ROOT, generate

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--build', type=Path, required=True)
parser.add_argument('--arduinojson', type=Path, required=True)
parser.add_argument('--html-root', type=Path, required=True)
parser.add_argument('--archive', type=Path, required=True)
parser.add_argument('--transfer-activity', action='store_true')
args = parser.parse_args()
args.build.mkdir(parents=True, exist_ok=True)
source = generate((ROOT / 'test/web_wire/legacy/src/network/CrossPointWebServer.cpp').read_text(),
                  (ROOT / 'test/web_wire/legacy/src/network/CrossPointWebServer.h').read_text())
assert source.count('#include "Cases.h"') == 1
if args.transfer_activity:
    from transfer_activity import generate_activity
    cases = generate_activity()
else:
    cases = '#include "CatalogCases.h"'
source = source.replace('#include "Cases.h"', cases)
cpp = args.build / 'server.cpp'
cpp.write_text(source)
binary = args.build / 'catalog'
subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', 'c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-DPLUGIN_CATALOG_STATUS_TEST', '-funsigned-char', '-UNDEBUG',
                '-O1', '-g', '-fsanitize=address,undefined', '-fno-omit-frame-pointer',
                *['-I' + str(path) for path in (ROOT / 'test/web_server/stubs', ROOT / 'test/web_server',
                                              args.html_root, ROOT, args.arduinojson,
                                              ROOT / 'rust/crates/xp-ffi/include')],
                str(cpp), str(ROOT / 'freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c'), str(ROOT / 'test/cmake/xp_ffi_host.cpp'), str(args.archive),
                '-o', str(binary)], check=True)
if args.transfer_activity:
    from difflib import unified_diff
    expected = (ROOT / 'test/web_server/transfer.golden').read_text()
    actual = subprocess.check_output([str(binary)], text=True)
    if actual != expected:
        raise SystemExit(''.join(unified_diff(expected.splitlines(True), actual.splitlines(True),
                                              'transfer.golden', 'observed')))
else:
    subprocess.run([str(binary)], check=True)
