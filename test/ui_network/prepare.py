"""Compile production network lifecycle methods against deterministic host leaves."""
from pathlib import Path
import re
import sys
ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
METHODS = {
    'UsbDriveActivity': ['onEnter', 'onExit', 'loop', 'restartToHome'],
    'WifiSelectionActivity': ['startWifiScan', 'requestScan', 'processWifiScanResults', 'appendHiddenNetworkEntry',
        'selectNetwork', 'hasAttemptedAutoSsid', 'tryAutoConnectCredential',
        'tryNextSavedNetworkFromScan', 'handleAutoConnectFailure',
        'showNetworkListFromAutoConnect', 'attemptConnection', 'checkConnectionStatus', 'loop', 'onComplete'],
    'CalibreConnectActivity': ['onEnter','onExit', 'onWifiSelectionComplete', 'startWebServer', 'loop'],
    'CrossPointWebServerActivity': ['onEnter','onNetworkModeSelected','onWifiSelectionComplete','onExit', 'startAccessPoint', 'startWebServer', 'loop'],
}
def extract(source, cls, name):
    match = re.search(r'^(?!\s*(?://|\*))[^{}\n;]*\b'+cls+'::'+name+r'\(', source, re.M)
    if not match:
        raise ValueError(f'Missing {cls}::{name}')
    start = match.start()
    begin = source.index('{', match.end())
    while True:
        level, i = 1, begin+1
        while level:
            level += (source[i] == '{') - (source[i] == '}')
            i += 1
        if name != cls or not source[i:].lstrip().startswith(','):
            return source[start:i]
        # A constructor's empty member initializer precedes its actual body.
        begin = source.index('{', i)
def helper(source, name):
    match = re.search(r'^(?:void|int|bool) '+name+r'\(', source, re.M)
    start = match.start()
    begin = source.index('{', match.end())
    level, i = 1, begin+1
    while level:
        level += (source[i] == '{') - (source[i] == '}')
        i += 1
    return source[start:i]
def generate(root=ROOT, frozen_usb=False, frozen_calibre=False, frozen_web=False, frozen_wifi=True):
    parts = []
    for cls, methods in METHODS.items():
        source = ((HERE/'original.inc').read_text() if (frozen_wifi and cls == 'WifiSelectionActivity') or (frozen_usb and cls == 'UsbDriveActivity') or (frozen_calibre and cls == 'CalibreConnectActivity') or (frozen_web and cls == 'CrossPointWebServerActivity')
                  else ((root/'test/web_wire/legacy' if cls in ('CalibreConnectActivity','CrossPointWebServerActivity') else root)/'src/activities/network'/f'{cls}.cpp').read_text())
        parts += [extract(source, cls, m) for m in methods]
    source = (HERE/'effects.cpp').read_text()
    source = source.replace('// PRODUCTION_METHODS', '\n\n'.join(parts))
    original = ((HERE/'original_helpers.inc').read_text() if frozen_web else (root/'test/web_wire/legacy/src/activities/network/CrossPointWebServerActivity.cpp').read_text())
    return source.replace('// PRODUCTION_HELPERS', '\n\n'.join(helper(original, name) for name in ['stopDnsServer', 'restartMdns', 'barsForRssi']))
if __name__ == '__main__':
    Path(sys.argv[1]).write_text(generate(Path(sys.argv[2]) if len(sys.argv)>2 else ROOT))


def storage_effects(owner):
    """Update only the server teardown and font release events from 5c4e609c."""
    cases = (HERE / "effects.golden").read_text().split("CASE:")
    for i, case in enumerate(cases):
        before = (f"DBG:{owner}:Free heap before SD font cache release: 123456 bytes\n"
                  "font-cache-release\n"
                  f"DBG:{owner}:Free heap before server alloc: 123456 bytes\n")
        if before not in case:
            continue
        case = case.replace(before, "font-storage-release\n")
        if "\nexit\n" in case and case.rfind("server-delete\n") > case.rfind("\nexit\n"):
            case = case.replace("server-delete\n", "").replace("\nexit\n", "\nexit\nserver-delete\n")
        if owner == "CAL" and case.startswith("calibre-loop-"):
            # 5058eb43 coalesces both 100 ms changes into the 6100 ms redraw.
            case = case.replace("upload-status\npaint\n", "upload-status\n", 2)
        cases[i] = case
    return "CASE:".join(cases).encode()
