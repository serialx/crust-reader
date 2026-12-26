#pragma once

#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <new>

// The two programs use the same host STL. Number only allocations under observation.
// Vector reserve failures throw here. This does not model target exception handling.
namespace attempts {
void* live[512]{};
int number, refused;
bool watching;
const char* fault;
bool planted(const char* name) { return fault && strcmp(name, fault) == 0; }

void* allocate(size_t bytes) {
  if (watching) {
    ++number;
    assert(number < 512);
    printf("allocate %d %zu %d\n", number, bytes, number == refused);
    if (number == refused) throw std::bad_alloc();
  }
  auto* p = malloc(bytes ? bytes : 1);
  if (!p) throw std::bad_alloc();
  if (watching) live[number] = p;
  return p;
}
void release(void* p) {
  if (!p) return;
  if (watching) {
    for (int i = 1; i <= number; ++i) {
      if (live[i] != p) continue;
      printf("release %d\n", i);
      live[i] = nullptr;
      break;
    }
  }
  free(p);
}
template <class F>
int observe(int fail, F fn) {
  number = 0;
  refused = fail;
  watching = true;
  try {
    fn();
  } catch (const std::bad_alloc&) {
    assert(fail && number >= fail);
    puts("host allocation threw");
  }
  watching = false;
  for (auto* p : live) assert(!p);
  assert(number >= fail);
  return number;
}
}  // namespace attempts
void* operator new(size_t n) { return attempts::allocate(n); }
void* operator new[](size_t n) { return attempts::allocate(n); }
void operator delete(void* p) noexcept { attempts::release(p); }
void operator delete[](void* p) noexcept { attempts::release(p); }
void operator delete(void* p, size_t) noexcept { attempts::release(p); }
void operator delete[](void* p, size_t) noexcept { attempts::release(p); }
template <class T, class... Args>
std::unique_ptr<T> makeUniqueNoThrow(Args... args) {
  try {
    return std::make_unique<T>(args...);
  } catch (const std::bad_alloc&) {
    puts("factory refused");
    return {};
  }
}
