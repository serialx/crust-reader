#include <HalClock.h>
#include <Logging.h>
#include <Memory.h>
#include <TrustedTime.h>
#include <WiFi.h>
#include <esp_mac.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_network_owner.h>

namespace {
struct WifiMutex {
  StaticSemaphore_t storage{};
  SemaphoreHandle_t handle = xSemaphoreCreateMutexStatic(&storage);
};
}  // namespace

extern "C" void* xp_wifi_mutex_create() { return makeUniqueNoThrow<WifiMutex>().release(); }
extern "C" void xp_wifi_mutex_destroy(void* p) { delete static_cast<WifiMutex*>(p); }

struct WifiPhysical {
  static constexpr XpWifiPhysical table() {
    return {[](void* o, uint8_t acquire) {
              auto mutex = static_cast<WifiMutex*>(o)->handle;
              if (acquire)
                xSemaphoreTake(mutex, portMAX_DELAY);
              else
                xSemaphoreGive(mutex);
            },
            [](uint8_t out[6]) -> int32_t {
              const auto result = esp_read_mac(out, ESP_MAC_WIFI_STA);
              if (result != ESP_OK) LOG_ERR("WIFI", "Failed to read station MAC (err=%d)", static_cast<int>(result));
              return result;
            },
            [] { WiFi.mode(WIFI_STA); },
            [] { WiFi.disconnect(); },
            [] { WiFi.scanNetworks(true); },
            [] { return static_cast<int32_t>(WiFi.scanComplete()); },
            [](uint32_t i, char out[33]) { strlcpy(out, WiFi.SSID(i).c_str(), 33); },
            [](uint32_t i) { return WiFi.RSSI(i); },
            [](uint32_t i) -> uint8_t { return WiFi.encryptionType(i) != WIFI_AUTH_OPEN; },
            [] { WiFi.scanDelete(); },
            [](const char* ssid, const char* password, uint8_t usePassword) {
              WiFi.persistent(false);
              WiFi.mode(WIFI_STA);
              WiFi.disconnect(true, true);
              delay(100);
              WiFi.setScanMethod(WIFI_ALL_CHANNEL_SCAN);
              WiFi.setSortMethod(WIFI_CONNECT_AP_BY_SIGNAL);
              uint8_t mac[6] = {};
              const esp_err_t macResult = esp_read_mac(mac, ESP_MAC_WIFI_STA);
              if (macResult == ESP_OK) {
                char hostname[sizeof("CrossPoint-Reader-") + 12];
                snprintf(hostname, sizeof(hostname), "CrossPoint-Reader-%02X%02X%02X%02X%02X%02X", mac[0], mac[1],
                         mac[2], mac[3], mac[4], mac[5]);
                WiFi.setHostname(hostname);
              } else
                LOG_ERR("WIFI", "Failed to read station MAC for hostname (err=%d)", static_cast<int>(macResult));
              if (usePassword)
                WiFi.begin(ssid, password);
              else
                WiFi.begin(ssid);
            },
            [] {
#ifdef CROSSPOINT_UI_ORACLE
              return uiOracleWifiConnectionStatus(static_cast<int32_t>(WiFi.status()));
#else
              return static_cast<int32_t>(WiFi.status());
#endif
            },
            []() -> uint8_t { return halClock.isAvailable(); },
            []() -> uint8_t { return halClock.syncFromNTP(); },
            [] { trustedtime::startSync(); }};
  }
};
const XpWifiPhysical XP_WIFI_PHYSICAL = WifiPhysical::table();
#if defined(CONFIG_IDF_TARGET_ESP32C3)
static_assert(sizeof(XpWifiPhysical) == 60);
#endif
