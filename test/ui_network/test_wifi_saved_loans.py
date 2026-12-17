"""Rust store and App owner with real native persistence leaves under ASan."""
import argparse
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import rust_link_flags

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--archive', required=True)
p.add_argument('--arduinojson', type=Path, required=True)
p.add_argument('--mbedtls', type=Path, required=True)
a = p.parse_args()
manager = (ROOT / 'src/activities/ActivityManager.cpp').read_text()
facts = manager.split('.facts = ', 1)[1].split(',\n      .with_result', 1)[0]
ownership = (ROOT / 'src/activities/OwnedLegacyActivity.h').read_text()
ownership = ownership[ownership.index('struct OwnedLegacyActivity {'):]
header = (ROOT / 'rust/crates/xp-ffi/include/xp_network_owner.h').read_text()
physical = header.split('} XpWifiPresentedText;', 1)[1].split('} XpWifiPhysical;', 1)[0]
fields = re.findall(r'\(\*(\w+)\)', physical)
assert len(fields) == 27
addon = Path(__file__).with_name('wifi_saved_loans.cpp.in').read_text()
prelude, main = addon.split('// MAIN\n')
source = Path(__file__).with_name('wifi_adoption.cpp.in').read_text().split('#include <xp_wifi_store.h>', 1)[0]
source = source.replace('extern "C" const XpWifiPhysical', prelude + '\nextern "C" const XpWifiPhysical')
assignments = r'''
  value.allow_auto = [](void*) -> uint8_t { return true; };
  value.connect = [](const char* ssid, const char* password, uint8_t usePassword) {
    assert(savedName == ssid && usePassword && savedPassword == password); ++connects;
  };
  value.connection_status = []() -> int32_t { return connection; };
  value.diagnostic = [](XpWifiDiagnostic event, XpAppText, uint32_t) { hiddenSaved += event == XP_WIFI_LOG_HIDDEN_SAVED; };
'''
source = source.replace('  return value;\n}();', assignments + '\n  return value;\n}();') + main
source = source.replace('@OWNERSHIP@', ownership).replace('@FACTS@', facts)
source = source.replace('#define LOG_ERR(...) ((void)0)', '#include <Logging.h>')
source = source.replace('@DEFAULTS@', '\n'.join(
    f'  value.{name} = &Unexpected<decltype(value.{name})>::call;' for name in fields))
with tempfile.TemporaryDirectory(prefix='wifi-saved-native-') as tmp:
    d = Path(tmp); cpp = d / 'saved.cpp'; binary = d / 'saved'; cpp.write_text(source)
    includes = [ROOT / 'test/settings_store/stubs', ROOT / 'src', ROOT / 'lib/Serialization',
                a.arduinojson, a.mbedtls / 'include', a.mbedtls / 'library', ROOT / 'test/ui_runtime']
    flags = [f'-I{x}' for x in includes]
    subprocess.run(['cc', '-c', str(a.mbedtls / 'library/base64.c'), *flags,
                    '-DMBEDTLS_CONFIG_FILE="oracle_mbedtls.h"', '-o', str(d / 'base64.o')], check=True)
    subprocess.run(['c++', '-std=c++20', '-O1', '-g', '-fsanitize=address', '-fno-omit-frame-pointer',
                    '-DARDUINOJSON_ENABLE_ARDUINO_STRING=0', '-DARDUINOJSON_ENABLE_ARDUINO_STREAM=0',
                    '-DARDUINOJSON_ENABLE_ARDUINO_PRINT=0', *flags,
                    str(ROOT / 'src/WifiCredentialStore.cpp'),
                    str(ROOT / 'lib/Serialization/ObfuscationUtils.cpp'),
                    str(d / 'base64.o'), str(cpp), *rust_link_flags(a.archive), '-o', str(binary)], check=True)
    for ssid, password in [('1', 'pw'), ('fifteen-letters!', 'p' * 15), ('long-saved-network-name', 'p' * 64)]:
        subprocess.run([str(binary), ssid, password], check=True)
