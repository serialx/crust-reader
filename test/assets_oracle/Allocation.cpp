#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <new>
static size_t attempts = 0, live = 0;
struct Allocation {
  void* pointer;
  size_t size;
  bool platform = false;
};
static Allocation tracked[64]{};
static size_t liveBytes = 0, peakBytes = 0, largest = 0;
static size_t platformAttempts = 0, platformLive = 0, platformLargest = 0;
static size_t growthSkip = 0, growthFailures = 0, failedGrowths = 0;
static void record(void* pointer, size_t size) {
  if (!pointer) return;
  for (auto& entry : tracked)
    if (!entry.pointer) {
      entry = {pointer, size};
      liveBytes += size;
      if (liveBytes > peakBytes) peakBytes = liveBytes;
      if (size > largest) largest = size;
      return;
    }
  std::abort();
}
static void forget(void* pointer) {
  if (!pointer) return;
  for (auto& entry : tracked)
    if (entry.pointer == pointer) {
      liveBytes -= entry.size;
      entry = {};
      return;
    }
}
void operator delete(void* pointer) noexcept {
  forget(pointer);
  std::free(pointer);
}
void operator delete(void* pointer, size_t) noexcept { ::operator delete(pointer); }
void operator delete[](void* pointer) noexcept {
  forget(pointer);
  std::free(pointer);
}
void operator delete[](void* pointer, size_t) noexcept { ::operator delete[](pointer); }
static bool fail([[maybe_unused]] size_t size) {
  const char* setting = std::getenv("ASSET_FAIL_ALLOC");
  const size_t index = attempts++;
  const bool refused = setting && index == std::strtoull(setting, nullptr, 10);
#ifdef XP_BOOK_ALLOCATION_TRACE
  std::fprintf(stderr, "REQUEST %zu %d\n", size, refused);
#endif
  return refused;
}
void* operator new(size_t size, const std::nothrow_t&) noexcept {
  if (fail(size)) return nullptr;
  void* p = ::operator new(size);
  record(p, size);
  return p;
}
void* operator new[](size_t size, const std::nothrow_t&) noexcept {
  if (fail(size)) return nullptr;
  void* p = ::operator new[](size);
  record(p, size);
  return p;
}
extern "C" void* heap_caps_malloc(size_t size, uint32_t) {
  if (fail(size)) return nullptr;
  void* p = std::malloc(size);
  if (p) ++live;
  record(p, size);
  return p;
}
extern "C" void* heap_caps_aligned_alloc(size_t align, size_t size, uint32_t) {
  if (fail(size)) return nullptr;
  void* p = nullptr;
  if (posix_memalign(&p, align, size)) return nullptr;
  ++live;
  record(p, size);
  return p;
}
extern "C" void* heap_caps_realloc(void* p, size_t size, uint32_t) {
  if (fail(size)) return nullptr;
  const bool had = p;
  size_t oldSize = 0;
  for (const auto& entry : tracked)
    if (entry.pointer == p) oldSize = entry.size;
  forget(p);
  void* r = std::realloc(p, size);
  if (r && !had) ++live;
  if (r)
    record(r, size);
  else
    record(p, oldSize);
  return r;
}
extern "C" void heap_caps_free(void* p) {
  for (const auto& entry : tracked)
    if (p && entry.pointer == p && entry.platform) std::abort();
  if (p) --live;
  forget(p);
  std::free(p);
}
extern "C" void xp_chapter_release_block(void*) { std::abort(); }
struct Report {
  ~Report() {
    if (std::getenv("ASSET_RESOURCES"))
      std::fprintf(stderr, "RESOURCE peak=%zu largest=%zu retained=%zu\n", peakBytes, largest, liveBytes);
    std::fprintf(stderr, "ALLOC %zu %zu\n", attempts, live);
  }
};
static Report report;
extern "C" size_t asset_allocation_attempts() { return attempts; }
extern "C" size_t asset_live_bytes() { return liveBytes; }
extern "C" size_t asset_peak_bytes() { return peakBytes; }
extern "C" void asset_reset_peak() { peakBytes = liveBytes; }

extern "C" void asset_fail_platform_growth(size_t skip, size_t count) {
  growthSkip = skip;
  growthFailures = count;
}
extern "C" size_t asset_failed_platform_growths() { return failedGrowths; }
extern "C" size_t asset_platform_attempts() { return platformAttempts; }
extern "C" size_t asset_platform_live() { return platformLive; }
extern "C" size_t asset_platform_largest() { return platformLargest; }
extern "C" void* xp_assets_platform_alloc(size_t size, uint32_t caps) {
  if (caps != 3) std::abort();
  ++platformAttempts;
  if (size > platformLargest) platformLargest = size;
  if (fail(size)) return nullptr;
  void* p = std::malloc(size);
  record(p, size);
  if (p) {
    ++live;
    ++platformLive;
    for (auto& entry : tracked)
      if (entry.pointer == p) entry.platform = true;
  }
  return p;
}
extern "C" void* xp_assets_platform_realloc(void* p, size_t size, uint32_t caps) {
  if (caps != 3 || !p) std::abort();
  ++platformAttempts;
  if (size > platformLargest) platformLargest = size;
  bool found = false;
  size_t oldSize = 0;
  for (const auto& entry : tracked)
    if (entry.pointer == p && entry.platform) {
      found = true;
      oldSize = entry.size;
    }
  if (!found) std::abort();
  if (growthSkip)
    --growthSkip;
  else if (growthFailures) {
    --growthFailures;
    ++failedGrowths;
    return nullptr;
  }
  if (fail(size)) return nullptr;
  forget(p);
  void* q = std::realloc(p, size);
  if (!q) {
    record(p, oldSize);
    for (auto& entry : tracked)
      if (entry.pointer == p) entry.platform = true;
    return nullptr;
  }
  record(q, size);
  for (auto& entry : tracked)
    if (entry.pointer == q) entry.platform = true;
  return q;
}
extern "C" void xp_assets_platform_free(void* p) {
  if (!p) return;
  bool found = false;
  for (const auto& entry : tracked)
    if (entry.pointer == p && entry.platform) found = true;
  if (!found) std::abort();
  --live;
  --platformLive;
  forget(p);
  std::free(p);
}
