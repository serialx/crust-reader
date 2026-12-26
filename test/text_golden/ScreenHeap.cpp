#include "ScreenHeap.h"

#include <unistd.h>
#include <xp_ffi.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iterator>
#include <limits>
#include <new>
#ifdef __APPLE__
#include <malloc/malloc.h>
#endif

extern "C" size_t xp_test_allocation_attempts();
extern "C" size_t xp_test_text_measurements();

namespace {
bool band, preparing, failed;
bool trackingSource;
size_t sourceAttempts, sourceDenied;
size_t totalBytes, requests, allowed = std::numeric_limits<size_t>::max(), rustBefore;

struct Request {
  char kind;
  size_t count, size;
};
Request sequence[16384];
size_t sequenceSize, measurementsBefore;
bool observing;
void observe(char kind, size_t count, size_t size) {
  if (!observing) return;
  if (sequenceSize == sizeof(sequence) / sizeof(*sequence)) std::abort();
  sequence[sequenceSize++] = {kind, count, size};
}

void rejectCAllocation() {
  if (band || preparing) {
    constexpr char message[] = "C allocation during prepared screen pass\n";
    const auto written = write(STDERR_FILENO, message, sizeof(message) - 1);
    (void)written;
    std::abort();
  }
}

void* rawMalloc(size_t bytes);
void* outstanding[1024];
size_t liveCount;
size_t requestNumber[1024], released[1024], releasedCount;

void release(void* p) {
  for (size_t i = 0; i < liveCount; ++i) {
    if (outstanding[i] == p) {
      if (releasedCount < std::size(released)) released[releasedCount++] = requestNumber[i];
      outstanding[i] = outstanding[--liveCount];
      requestNumber[i] = requestNumber[liveCount];
      break;
    }
  }
  std::free(p);
}

void* allocate(size_t bytes, bool checked) {
  observe(checked ? 'N' : 'n', 1, bytes);
  if (band) {
    std::fprintf(stderr, "C++ allocation of %zu bytes during band paint\n", bytes);
    std::abort();
  }
  if (trackingSource && checked && sourceAttempts++ == sourceDenied) return nullptr;
  if (preparing) {
    if (!checked) {
      std::fprintf(stderr, "Unchecked allocation of %zu bytes during preparation\n", bytes);
      std::abort();
    }
    if (requests++ == allowed) {
      failed = true;
      return nullptr;
    }
  }
  void* p = rawMalloc(bytes ? bytes : 1);
  if ((preparing || (trackingSource && checked)) && p) {
    if (liveCount == std::size(outstanding)) std::abort();
    requestNumber[liveCount] = requests;
    outstanding[liveCount++] = p;
    totalBytes += bytes;
  }
  return p;
}
}  // namespace

namespace screenHeap {
void measured(const char* operation) {
  if (band) {
    std::fprintf(stderr, "%s measurement during band paint\n", operation);
    std::abort();
  }
}
void beginSource(size_t denied) {
  sourceAttempts = 0;
  sourceDenied = denied;
  trackingSource = true;
}
size_t endSource() {
  trackingSource = false;
  return sourceAttempts;
}
void beginSequence() {
  sequenceSize = 0;
  observing = true;
}
void printSequence() {
  observing = false;
  std::printf("TRACE %zu\n", sequenceSize);
  for (size_t i = 0; i < sequenceSize; ++i) {
    std::printf("%c %zu %zu\n", sequence[i].kind, sequence[i].count, sequence[i].size);
  }
}
void beginBand() {
  endBand();
  band = true;
  preparing = false;
  rustBefore = xp_test_allocation_attempts();
  measurementsBefore = xp_test_text_measurements();
}
void endBand() {
  if (band && measurementsBefore != xp_test_text_measurements()) measured("Rust text");
  if (band && rustBefore != xp_test_allocation_attempts()) {
    std::fprintf(stderr, "Rust heap request during band paint\n");
    std::abort();
  }
  band = false;
}
bool releasedInOrder(const size_t* expected, size_t count) {
  return count == releasedCount && !memcmp(expected, released, count * sizeof(size_t));
}
void beginPreparation() {
  releasedCount = 0;
  preparing = true;
  totalBytes = 0;
  requests = 0;
  failed = false;
}
void endPreparation() { preparing = false; }
void failAfter(size_t count) { allowed = count; }
size_t preparationRequests() { return requests; }
size_t heldBytes() { return totalBytes; }
bool injected() { return failed; }
void requireReleased() {
  if (!liveCount) return;
  // Only the shared bidi workspace can outlive the screen. Check its actual pointer.
  void* bidi = xp_native_bidi_acquire(XP_BIDI_WORKSPACE_SIZE, XP_BIDI_WORKSPACE_ALIGNMENT);
  if (bidi) xp_native_bidi_release();
  if (liveCount == 1 && outstanding[0] == bidi) return;
  std::fprintf(stderr, "Preparation allocation survived owner teardown\n");
  std::abort();
}
}  // namespace screenHeap

void* operator new(size_t n) {
  if (auto* p = allocate(n, false)) return p;
  std::abort();
}
void* operator new[](size_t n) { return ::operator new(n); }
void* operator new(size_t n, const std::nothrow_t&) noexcept { return allocate(n, true); }
void* operator new[](size_t n, const std::nothrow_t&) noexcept { return allocate(n, true); }
void operator delete(void* p) noexcept { release(p); }
void operator delete[](void* p) noexcept { release(p); }
void operator delete(void* p, size_t) noexcept { release(p); }
void operator delete[](void* p, size_t) noexcept { release(p); }

#ifdef __APPLE__
namespace {
void* rawMalloc(size_t n) { return malloc_zone_malloc(malloc_default_zone(), n); }
}  // namespace
extern "C" void* malloc(size_t n) {
  observe('m', 1, n);
  rejectCAllocation();
  return rawMalloc(n);
}
extern "C" void* calloc(size_t n, size_t size) {
  observe('c', n, size);
  rejectCAllocation();
  return malloc_zone_calloc(malloc_default_zone(), n, size);
}
extern "C" void* realloc(void* p, size_t n) {
  observe('r', 1, n);
  rejectCAllocation();
  return malloc_zone_realloc(p ? malloc_zone_from_ptr(p) : malloc_default_zone(), p, n);
}
#else
extern "C" void* __real_malloc(size_t);
extern "C" void* __real_calloc(size_t, size_t);
extern "C" void* __real_realloc(void*, size_t);
namespace {
void* rawMalloc(size_t n) { return __real_malloc(n); }
}  // namespace
extern "C" void* __wrap_malloc(size_t n) {
  observe('m', 1, n);
  rejectCAllocation();
  return __real_malloc(n);
}
extern "C" void* __wrap_calloc(size_t n, size_t size) {
  observe('c', n, size);
  rejectCAllocation();
  return __real_calloc(n, size);
}
extern "C" void* __wrap_realloc(void* p, size_t n) {
  observe('r', 1, n);
  rejectCAllocation();
  return __real_realloc(p, n);
}
#endif
