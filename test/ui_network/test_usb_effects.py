"""Run the frozen effects cases against the USB session and its physical test leaves."""
import difflib
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import prepare

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]

source = prepare.generate(frozen_usb=True, frozen_calibre=True, frozen_web=True)
start = re.search(r'struct UsbDriveActivity\s*:\s*Activity\s*{', source).start()
end = source.index('\n};', start) + 3
source = source[:start] + (HERE / 'usb_effects.inc').read_text() + source[end:]
for method in prepare.METHODS['UsbDriveActivity']:
    source = source.replace(prepare.extract(source, 'UsbDriveActivity', method), '')
source = source.replace('int main() {', 'int main() { installUsb();')
source = '#include <xp_ui_network.h>\n#include "physical_defaults.h"\n' + source

with tempfile.TemporaryDirectory() as directory:
    out = Path(directory)
    (out / 'effects.cpp').write_text(source)
    subprocess.run(['c++', '-std=c++20', '-DXP_SD_FONT_CATALOG', '-DXP_APP_TEST', '-pthread',
                    '-I', ROOT / 'test/sdfont_legacy/abi', '-I', ROOT / 'test/ui_runtime',
                    '-I', ROOT / 'test/reader_lifecycle', '-I', ROOT / 'rust/crates/xp-ffi/include',
                    out / 'effects.cpp', ROOT / 'test/cmake/xp_ffi_host.cpp', sys.argv[1],
                    '-o', out / 'effects'], check=True)
    actual = subprocess.check_output([out / 'effects'])
    expected = (HERE / 'effects.golden').read_bytes().replace(b'reset-ui\n', b'font-storage-release\n')
    if actual != expected:
        sys.stderr.writelines(difflib.unified_diff(expected.decode().splitlines(True), actual.decode().splitlines(True)))
        raise SystemExit(1)
