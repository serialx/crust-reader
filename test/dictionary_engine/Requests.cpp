// Track the Rust allocator and native lookup arrays together. Exclude the
// fake filesystem's containers and the harness's own strings.
#define heap_caps_malloc hostMalloc
#define heap_caps_free hostFree
#define heap_caps_realloc hostRealloc
#include "../cmake/xp_ffi_host.cpp"
#undef heap_caps_malloc
#undef heap_caps_free
#undef heap_caps_realloc

#include <algorithm>
#include <cassert>
#include <cstdio>

namespace {
struct Block {
  void* ptr;
  size_t bytes;
};
Block blocks[64];
size_t live, peak, largest, attempts, refuse;
bool tracing;

void* request(size_t bytes) {
  if (tracing && ++attempts == refuse) return nullptr;
  auto* ptr = std::malloc(bytes);
  if (!tracing || !ptr) return ptr;
  for (auto& block : blocks) {
    if (block.ptr) continue;
    block = {ptr, bytes};
    live += bytes;
    peak = std::max(peak, live);
    largest = std::max(largest, bytes);
    return ptr;
  }
  std::abort();
}
void release(void* ptr) {
  if (!ptr) return;
  for (auto& block : blocks) {
    if (block.ptr != ptr) continue;
    live -= block.bytes;
    block = {};
    break;
  }
  std::free(ptr);
}
}  // namespace

void startRequests(size_t fault) {
  assert(!live);
  attempts = peak = largest = 0;
  refuse = fault;
  tracing = true;
}
size_t endRequests() {
  tracing = false;
  printf("requests %zu largest %zu peak %zu live %zu\n", attempts, largest, peak, live);
  return attempts;
}

extern "C" void* heap_caps_malloc(size_t bytes, uint32_t) { return request(bytes); }
extern "C" void heap_caps_free(void* ptr) { release(ptr); }
extern "C" void* heap_caps_realloc(void* ptr, size_t bytes, uint32_t caps) {
  assert(!tracing);
  return hostRealloc(ptr, bytes, caps);
}
void* operator new[](size_t bytes) {
  if (auto* p = std::malloc(bytes)) return p;
  throw std::bad_alloc();
}
void* operator new[](size_t bytes, const std::nothrow_t&) noexcept { return request(bytes); }
void operator delete[](void* ptr) noexcept { release(ptr); }
