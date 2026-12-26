// Include the host stubs with a recorder for all three Rust allocation paths.
// The generic block hook reports zero for aligned requests and skips realloc.
#define XP_FFI_HOST_EXTERNAL_HEAP
#include "../cmake/xp_ffi_host.cpp"

extern "C" bool xp_test_heap_block(size_t size);
extern "C" void* heap_caps_malloc(size_t size, uint32_t) {
  return xp_test_heap_block(size) ? std::malloc(size) : nullptr;
}
extern "C" void* heap_caps_aligned_alloc(size_t alignment, size_t size, uint32_t) {
  void* result = nullptr;
  if (!xp_test_heap_block(size)) return nullptr;
  return posix_memalign(&result, alignment, size) == 0 ? result : nullptr;
}
extern "C" void* heap_caps_realloc(void* ptr, size_t size, uint32_t) {
  return xp_test_heap_block(size) ? std::realloc(ptr, size) : nullptr;
}
extern "C" void heap_caps_free(void* ptr) { std::free(ptr); }
