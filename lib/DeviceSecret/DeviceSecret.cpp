#include "DeviceSecret.h"

#include <Logging.h>
#include <esp_random.h>
#include <nvs.h>
#include <xp_hal.h>

#include <mutex>

namespace {
std::mutex lock;
}  // namespace

extern "C" {
void xp_secret_lock() { lock.lock(); }
void xp_secret_unlock() { lock.unlock(); }
bool xp_secret_open(uint32_t* handle) { return nvs_open("devid", NVS_READWRITE, handle) == ESP_OK; }
uint8_t xp_secret_read(uint32_t handle, uint8_t* bytes, size_t* length) {
  *length = 32;
  const auto err = nvs_get_blob(handle, "secret", bytes, length);
  if (err == ESP_OK) return 0;
  return err == ESP_ERR_NVS_NOT_FOUND ? 1 : 2;
}
void xp_secret_random(uint8_t* bytes) { esp_fill_random(bytes, 32); }
bool xp_secret_write(uint32_t handle, const uint8_t* bytes) {
  return nvs_set_blob(handle, "secret", bytes, 32) == ESP_OK;
}
bool xp_secret_commit(uint32_t handle) { return nvs_commit(handle) == ESP_OK; }
void xp_secret_close(uint32_t handle) { nvs_close(handle); }
void xp_secret_unavailable() { LOG_ERR("DSEC", "Device secret unavailable"); }
}

bool deviceSecret(uint8_t (&out)[32]) { return xp_hal_secret(out); }
