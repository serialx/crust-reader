#if BOARD_HAS_PSRAM
void* fiFontMalloc(size_t bytes) {
  void* p = heap_caps_malloc(bytes, MALLOC_CAP_SPIRAM);
  return p ? p : heap_caps_malloc(bytes, MALLOC_CAP_INTERNAL);
}
void* fiFontRealloc(void* ptr, size_t bytes) {
  void* p = heap_caps_realloc(ptr, bytes, MALLOC_CAP_SPIRAM);
  return p || !bytes ? p : heap_caps_realloc(ptr, bytes, MALLOC_CAP_INTERNAL);
}
#else
void* fiFontMalloc(size_t bytes) { return malloc(bytes); }
#endif
