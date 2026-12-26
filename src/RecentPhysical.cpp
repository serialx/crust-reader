#include <HalStorage.h>
#include <Logging.h>

#include <mutex>

#include "RecentBooksStore.h"

static_assert(sizeof(String) <= 8 * sizeof(uintptr_t) && alignof(String) <= alignof(uintptr_t));

extern "C" {
void xp_recent_mutex(bool acquire) {
  static std::mutex mutex;
  if (acquire)
    mutex.lock();
  else
    mutex.unlock();
}
bool xp_recent_exists(const char* path) { return Storage.exists(path); }
void xp_recent_init(void* p) { new (p) String(); }
void xp_recent_destroy(String* data) { data->~String(); }
XpStoreBytes xp_recent_read(String* data, const char* path) {
  *data = Storage.readFile(path);
  return recent_books::bytes({data->c_str(), data->length()});
}
bool xp_recent_append(void* p, const uint8_t* data, size_t n) {
  return static_cast<String*>(p)->concat(reinterpret_cast<const char*>(data), n) != 0;
}
void xp_recent_mkdir(const char* path) { Storage.mkdir(path); }
bool xp_recent_write(const String* data, const char* path) { return Storage.writeFile(path, *data); }
void xp_recent_error(const char* tag, const char* message, XpStoreBytes tail) {
  LOG_ERR(tag, "%s%.*s", message, static_cast<int>(tail.len), reinterpret_cast<const char*>(tail.data));
}
void xp_recent_loaded(size_t n) { LOG_DBG("RBS", "Recent books loaded from file (%d entries)", static_cast<int>(n)); }
void xp_recent_oom(size_t n) { LOG_ERR("RBS", "Failed to allocate %zu bytes", n); }
}
