#include <Logging.h>

#include <mutex>

// Keep the two native mutexes together so first use constructs both.
extern "C" {
void xp_wifi_lock(bool file, bool acquire) {
  static std::mutex locks[2];
  auto& mutex = locks[file];
  if (acquire)
    mutex.lock();
  else
    mutex.unlock();
}
void xp_wifi_message(bool debug, const char* message) {
  if (debug) {
    LOG_DBG("WCS", "%s", message);
  } else {
    LOG_ERR("WCS", "%s", message);
  }
}
void xp_wifi_loaded(size_t n) { LOG_DBG("WCS", "Loaded %zu WiFi credentials from file", n); }
void xp_wifi_full(size_t limit) { LOG_DBG("WCS", "Cannot add more networks, limit of %zu reached", limit); }
void xp_wifi_oversize(size_t n) { LOG_ERR("WCS", "Discarding oversized password (%zu bytes)", n); }
void xp_wifi_mismatch(size_t expected, size_t actual) {
  LOG_ERR("WCS", "Discarding corrupted password (expected %zu bytes, decoded %zu)", expected, actual);
}
void xp_wifi_resave_failed() {
  LOG_ERR("PERSIST", "Failed to resave %s after format update", "/.crosspoint/wifi.json");
}
}
