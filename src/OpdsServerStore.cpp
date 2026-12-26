#include <Logging.h>
#include <xp_settings.h>

#include <memory>
#include <mutex>

#include "CrossPointSettings.h"

static_assert(sizeof(std::mutex) <= 8 * sizeof(uintptr_t) && alignof(std::mutex) <= alignof(uintptr_t));
static_assert(sizeof(SETTINGS.opdsDownloadFolder) == 64);
extern "C" {
// The Rust row owner publishes its length here. Home can sample it while a
// save is blocked without taking a file lock or calling back into Rust.
size_t XP_SERVER_LEN = 0;
size_t xp_servers_count() { return __atomic_load_n(&XP_SERVER_LEN, __ATOMIC_RELAXED); }
void xp_servers_resave_failed() {
  LOG_ERR("PERSIST", "Failed to resave %s after format update", "/.crosspoint/opds.json");
}
char* xp_servers_folder() { return SETTINGS.opdsDownloadFolder; }
uint8_t* xp_servers_format() { return &SETTINGS.opdsFilenameFormat; }
void xp_servers_init_visit(std::mutex* p) { new (p) std::mutex; }
void xp_servers_destroy_visit(std::mutex* p) { std::destroy_at(p); }
void xp_servers_lock_visit(std::mutex* p, bool take) {
  if (take)
    p->lock();
  else
    p->unlock();
}
void xp_servers_failed(int index, bool remove) {
  if (remove) {
    LOG_ERR("OPS", "Failed to remove OPDS server at index %d", index);
  } else if (index < 0) {
    LOG_ERR("OPS", "Failed to add OPDS server");
  } else {
    LOG_ERR("OPS", "Failed to update OPDS server at index %d", index);
  }
}
}
