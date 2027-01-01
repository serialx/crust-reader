#include <HalMemory.h>
#include <cstdarg>
#include <cstring>
#include <new>
#include "activities/ActivityManager.h"
#include "activities/RenderLock.h"

extern "C" {
#ifdef __XTENSA__
// GCC reconstructs the caller PC from the windowed ABI's encoded A0.
[[noreturn]] void abort_at(uintptr_t caller);
void abort() {
  auto pc = __builtin_extract_return_addr(__builtin_return_address(0));
  abort_at(reinterpret_cast<uintptr_t>(pc));
}
#endif
void board_write(const void*, size_t);
bool board_is_render();
void* xp_platform_render_lock_token();
void board_wait_paint();
void* __dso_handle;
int __cxa_atexit(void (*)(void*), void*, void*) { return 0; }
int _write(int, const void* p, int n) {
  board_write(p, n);
  return n;
}
_reent* __getreent() {
  static _reent app = _REENT_INIT(app);
  static _reent render = _REENT_INIT(render);
  return board_is_render() ? &render : &app;
}
void* _malloc_r(_reent*, size_t size) { return malloc(size); }
void* _calloc_r(_reent*, size_t n, size_t size) { return calloc(n, size); }
void* _realloc_r(_reent*, void* p, size_t size) { return realloc(p, size); }
void _free_r(_reent*, void* p) { free(p); }
void* heap_caps_aligned_alloc(size_t, size_t, uint32_t);
void* aligned_alloc(size_t align, size_t size) { return heap_caps_aligned_alloc(align, size, 0); }
void* _memalign_r(_reent*, size_t align, size_t size) { return aligned_alloc(align, size); }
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
void fiFontFree(void* ptr) { free(ptr); }
}

void logPrintf(const char* level, const char* module, const char* format, ...) {
  // Shared diagnostics may include the selected network or an authenticated
  // URL. Drop those arguments before they can be formatted or queued.
  if (!strcmp(module, "WiFi") || !strcmp(module, "WIFI") || strstr(format, "SSID")) return;
#ifndef CROSSPOINT_UI_ORACLE
  if (!strcmp(module, "HTTP") && strstr(format, "%s")) return;
#endif
  char text[256];
  int used = snprintf(text, sizeof(text), "[%lu] [%s] [%s] ", (unsigned long)board_millis(), level, module);
  if (used < 0 || used >= int(sizeof(text))) return;
  va_list args;
  va_start(args, format);
  int n = vsnprintf(text + used, sizeof(text) - used, format, args);
  va_end(args);
  if (n < 0) return;
  used = std::min(used + n, int(sizeof(text)) - 2);
  text[used++] = '\r';
  text[used++] = '\n';
  board_write(text, used);
}
namespace {
HalMemory::HeapStats stats(uint32_t caps) {
  return {heap_caps_get_free_size(caps), heap_caps_get_total_size(caps),
          heap_caps_get_minimum_free_size(caps), heap_caps_get_largest_free_block(caps)};
}
}
HalMemory::HeapStats HalMemory::getDefaultHeap() { return stats(0); }
HalMemory::HeapStats HalMemory::getInternalHeap() { return stats(MALLOC_CAP_INTERNAL); }
HalMemory::HeapStats HalMemory::getPsramHeap() { return stats(MALLOC_CAP_SPIRAM); }
void HalMemory::PsramDeleter::operator()(uint8_t* p) const { heap_caps_free(p); }
HalMemory::PsramBuffer HalMemory::allocatePsram(size_t n) {
  return PsramBuffer(static_cast<uint8_t*>(heap_caps_malloc(n, MALLOC_CAP_SPIRAM)));
}

GuestCaches& guestCaches() {
  static GuestCaches caches;
  return caches;
}
void GuestCaches::registerSink(Sink sink) {
  assert(count < std::size(sinks) && (!count || sinks[count-1].priority < sink.priority));
  sinks[count++] = std::move(sink);
}
bool GuestCaches::ensureFree(size_t bytes) {
  for (unsigned i = 0; i < count && freeBytes() < bytes; ++i) sinks[i].release(bytes);
  return freeBytes() >= bytes;
}

ActivityManager::ActivityManager(GfxRenderer& gfx, MappedInputManager& input) : renderer(gfx), mappedInput(input) {}
ActivityManager::~ActivityManager() = default;
void ActivityManager::requestUpdateAndWait() { board_wait_paint(); }
RenderLock::RenderLock(Mode mode) {
  isLocked = (mode == Mode::Try ? xp_platform_render_try_lock() : xp_platform_render_lock()) != nullptr;
}
RenderLock::RenderLock(Activity&) : RenderLock(Mode::Blocking) {}
RenderLock::~RenderLock() { unlock(); }
void RenderLock::unlock() {
  if (isLocked) xp_platform_render_unlock(xp_platform_render_lock_token());
  isLocked = false;
}
bool RenderLock::heldByCaller() { return xp_platform_render_owned(); }
bool RenderLock::peek() {
  if (auto token = xp_platform_render_try_lock()) {
    xp_platform_render_unlock(token);
    return false;
  }
  return true;
}
