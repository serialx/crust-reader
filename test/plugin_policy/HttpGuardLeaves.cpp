#include <HalStorage.h>
#include <Logging.h>
#include <esp_wifi.h>

#include <cstdlib>

#include "network/HttpTransfer.h"
#include "xp_plugin.h"

// The host drain still calls the native diagnostics to record the original event transcript.
#include "../net_diagnostics/legacy/event.inc"

namespace httptransfer {
namespace {
int32_t getPowerSave(int32_t* mode) {
  wifi_ps_type_t value;
  const auto error = esp_wifi_get_ps(&value);
  if (error == ESP_OK) *mode = value;
  return error;
}
int32_t setPowerSave(int32_t mode) { return esp_wifi_set_ps(static_cast<wifi_ps_type_t>(mode)); }
void diagnostic(XpHttpDiagnostic event, XpHttpBytes, XpHttpBytes, size_t error, size_t) {
  if (event == XP_HTTP_LOG_GUARD_ENTER_FAILED) {
    LOG_ERR("WIFI", "Failed to disable WiFi power-save: %d", static_cast<int>(error));
  } else if (event == XP_HTTP_LOG_GUARD_RESTORE_FAILED) {
    LOG_ERR("WIFI", "Failed to restore WiFi power-save: %d", static_cast<int>(error));
  } else {
    std::abort();
  }
}
constexpr XpHttpRadioLeaves radio{getPowerSave, setPowerSave};
constexpr XpHttpDiagnosticsRetireZ1 diagnostics{diagnostic};
constexpr XpHttpLeaves physical{nullptr, nullptr, &radio, nullptr, &diagnostics};
}  // namespace
const XpHttpLeaves& leaves() { return physical; }
}  // namespace httptransfer

void sleepImageChanged(const char*) {}

// Model an empty cache directory for the sleep image install. The Home
// differential exercises enumeration and removal with real cache names.
extern "C" bool xp_card_open(HalFile*, const char* path) {
  if (std::string_view(path) != "/.crosspoint") std::abort();
  return true;
}
extern "C" bool xp_card_directory(HalFile*) { return true; }
extern "C" bool xp_card_next(HalFile*, HalFile*) { return false; }
extern "C" bool xp_card_exists(const char* p) { return std::string_view(p) == "/.crosspoint"; }
extern "C" bool xp_card_write_open(HalFile*, const char* path) {
  if (std::string_view(path) != "/.crosspoint/library.dirty") std::abort();
  oracle::record("library-dirty");
  return true;
}
extern "C" bool xp_card_close(HalFile*) { return true; }
extern "C" void xp_card_drop(HalFile*) {}
