"""Exercise the production Wi-Fi mutex lifetime, including failed creation."""
import os
from pathlib import Path
import subprocess
import tempfile

root = Path(__file__).resolve().parents[2]
source = (root / 'src/activities/network/WifiSelectionPhysical.cpp').read_text()
mutex = source[source.index('namespace {'):source.index('struct WifiPhysical')]
program = r'''
#include <cassert>
#include <memory>
struct StaticSemaphore_t {
  static inline int live;
  StaticSemaphore_t() { ++live; }
  ~StaticSemaphore_t() { --live; }
};
using SemaphoreHandle_t = StaticSemaphore_t*;
SemaphoreHandle_t xSemaphoreCreateMutexStatic(StaticSemaphore_t* storage) { return storage; }
bool fail;
template<class T> std::unique_ptr<T> makeUniqueNoThrow() {
  return fail ? nullptr : std::make_unique<T>();
}
''' + mutex + r'''
int main() {
  fail = true;
  assert(!xp_wifi_mutex_create() && !StaticSemaphore_t::live);
  fail = false;
  auto* first = static_cast<WifiMutex*>(xp_wifi_mutex_create());
  auto* second = static_cast<WifiMutex*>(xp_wifi_mutex_create());
  assert(first->handle == &first->storage && second->handle == &second->storage);
  assert(first != second && StaticSemaphore_t::live == 2);
  xp_wifi_mutex_destroy(first);
  assert(StaticSemaphore_t::live == 1);
  xp_wifi_mutex_destroy(second);
  assert(!StaticSemaphore_t::live);
}
'''
with tempfile.TemporaryDirectory(prefix='wifi-teardown-') as temporary:
    path = Path(temporary)
    (path / 'test.cpp').write_text(program)
    binary = path / 'test'
    subprocess.run([os.environ.get('CXX', 'c++'), '-std=c++20', '-Wall', '-Wextra', '-Werror',
                    str(path / 'test.cpp'), '-o', str(binary)], check=True)
    subprocess.run([str(binary)], check=True)
