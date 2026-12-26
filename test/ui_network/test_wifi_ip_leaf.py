"""Compile the production physical IP leaf with a deterministic SDK boundary."""
from pathlib import Path
import os
import subprocess
import tempfile

root = Path(__file__).resolve().parents[2]
source = (root / 'src/network/WebPhysical.cpp').read_text()
start = source.index('uint32_t xp_web_address(')
body = source[start:source.index('uint32_t xp_web_radio_mode(', start)]
ffi = root / 'rust/crates/xp-ffi/src'
web = (ffi / 'web.rs').read_text()
wifi = (ffi / 'app/wifi.rs').read_text()
writer = web[web.index('// SAFETY: Samples'):web.index('// Web file-route policy')]
station = wifi[wifi.index('    fn station_address('):wifi.index('    fn drain_plugins(')]
ui = (root / 'rust/crates/xp-ui/src/network/mod.rs').read_text()
ipv4 = ui[ui.index('/// Write four decimal'):ui.index('/// Catalog and Wi-Fi')]
driver = f"""
pub mod network {{ {ipv4} }}
mod web {{ use crate as xp_ui; {writer} }}
{station}
#[no_mangle]
pub extern "C" fn picker(out: &mut [u8; 16]) {{ network::ipv4(station_address(), out); }}
"""
program = r'''
#include <array>
#include <cassert>
#include <cstdint>
#include <cstring>
struct IPAddress {
  std::array<unsigned char, 4> value;
  operator uint32_t() const {
    uint32_t address;
    std::memcpy(&address, value.data(), sizeof(address));
    return address;
  }
};
struct Radio {
  IPAddress value;
  int samples = 0;
  IPAddress localIP() { ++samples; return value; }
  IPAddress softAPIP() { assert(false); }
} WiFi;
extern "C" BODY
extern "C" void picker(char*);
int main() {
  for (const auto value : {std::array<unsigned char,4>{255,255,255,255}, {0,0,0,0}}) {
    WiFi.value.value = value;
    char guarded[18]; std::memset(guarded, 'X', sizeof guarded);
    WiFi.samples = 0;
    picker(guarded+1);
    assert(WiFi.samples == 1);
    const char* expected=value[0]?"255.255.255.255":"0.0.0.0";
    assert(std::memchr(guarded+1,0,16));
    assert(std::strcmp(guarded+1,expected)==0);
    assert(guarded[0]=='X'&&guarded[17]=='X');
  }
}
'''.replace('BODY', body)
with tempfile.TemporaryDirectory(prefix='wifi-ip-leaf-') as temporary:
    path = Path(temporary)
    cpp = path / 'test.cpp'
    cpp.write_text(program)
    (path / 'leaf.rs').write_text(driver)
    library = path / 'libleaf.a'
    subprocess.run(['rustc', '--edition=2021', '--crate-type=staticlib', '-Cpanic=abort',
                    str(path / 'leaf.rs'), '-o', str(library)], check=True)
    binary = path / 'test'
    subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++17', '-Wall', '-Wextra', '-Werror', str(cpp), str(library), '-o', str(binary)], check=True)
    subprocess.run([str(binary)], check=True)
print('Wi-Fi IP leaf: maximum/zero address, NUL and guard bytes PASS')
