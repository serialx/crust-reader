"""Exercise the allocation-free discovery reply at the firmware buffer boundary."""
import argparse
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument('--build', type=Path, required=True)
parser.add_argument('--source', type=Path, default=root / 'test/web_wire/legacy/src/network/CrossPointWebServer.cpp')
args = parser.parse_args()
args.build.mkdir(parents=True, exist_ok=True)
source = args.source.read_text()
start = source.index('char message[96]', source.index('.reply ='))
body = source[start:source.index('sendto(', start)]
program = r'''
#include <algorithm>
#include <cassert>
#include <cstdio>
#include <string>
#include <string_view>
struct XpWebText {
  const unsigned char* data;
  size_t len;
  XpWebText(std::string_view s) : data(reinterpret_cast<const unsigned char*>(s.data())), len(s.size()) {}
};
std::string reply(XpWebText prefix, XpWebText host, XpWebText suffix) {
''' + body.replace('return;', 'return {};') + r'''
  return std::string(message, std::min(static_cast<size_t>(len), sizeof(message)-1));
}
int main() {
  for (size_t size = 1; size <= 128; ++size) {
    const std::string name(size, 'x');
    for (unsigned port : {81, 65535}) {
      const std::string prefix = "crosspoint (on ";
      const std::string suffix = ");" + std::to_string(port);
      assert(reply(XpWebText(prefix), XpWebText(name), XpWebText(suffix)) == (prefix+name+suffix).substr(0,95));
    }
  }
}
'''
test = args.build / 'discovery.cpp'
test.write_text(program)
exe = args.build / 'discovery'
subprocess.run(['c++', '-std=c++20', '-O1', '-fsanitize=address,undefined', str(test), '-o', str(exe)], check=True)
subprocess.run([str(exe)], check=True)
