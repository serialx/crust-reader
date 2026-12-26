#include <Logging.h>
#include <xp_settings.h>

#include <mutex>

extern "C" {
void xp_recent_mutex(bool acquire) {
  static std::mutex mutex;
  if (acquire)
    mutex.lock();
  else
    mutex.unlock();
}
void xp_recent_error(const char* tag, const char* message, XpStoreBytes tail) {
  LOG_ERR(tag, "%s%.*s", message, static_cast<int>(tail.len), reinterpret_cast<const char*>(tail.data));
}
void xp_recent_loaded(size_t n) { LOG_DBG("RBS", "Recent books loaded from file (%d entries)", static_cast<int>(n)); }
void xp_recent_oom(size_t n) { LOG_ERR("RBS", "Failed to allocate %zu bytes", n); }
}
