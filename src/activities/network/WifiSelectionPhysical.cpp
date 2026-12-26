#include <HalClock.h>
#include <I18n.h>
#include <Memory.h>
#include <TrustedTime.h>
#include <WiFi.h>
#include <esp_mac.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_network_owner.h>

#include "MappedInputManager.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct WifiMutex {
  StaticSemaphore_t storage{};
  SemaphoreHandle_t handle = xSemaphoreCreateMutexStatic(&storage);
};
}  // namespace

extern "C" void* xp_wifi_mutex_create() { return makeUniqueNoThrow<WifiMutex>().release(); }
extern "C" void xp_wifi_mutex_destroy(void* p) { delete static_cast<WifiMutex*>(p); }

struct WifiPhysical {
  static void screenFacts(void*, XpUiWifiLayout*);
  static constexpr XpWifiPhysical table() {
    return {[](void* o, uint8_t acquire) {
              auto mutex = static_cast<WifiMutex*>(o)->handle;
              if (acquire)
                xSemaphoreTake(mutex, portMAX_DELAY);
              else
                xSemaphoreGive(mutex);
            },
            screenFacts,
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
            [](char out[16]) {
              IPAddress ip = WiFi.localIP();
              snprintf(out, 16, "%d.%d.%d.%d", ip[0], ip[1], ip[2], ip[3]);
            },
            []() -> uint8_t { return halClock.isAvailable(); },
            []() -> uint8_t { return halClock.syncFromNTP(); },
            [] { trustedtime::startSync(); }};
  }
};
const XpWifiPhysical XP_WIFI_PHYSICAL = WifiPhysical::table();
#if defined(CONFIG_IDF_TARGET_ESP32C3)
static_assert(sizeof(XpWifiPhysical) == 68);
#endif

void WifiPhysical::screenFacts(void*, XpUiWifiLayout* out) {
  const auto fonts = uiScaleSpec();
  freeink::ui::DeviceContext device;
  device.width = renderer.getScreenWidth();
  device.height = renderer.getScreenHeight();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  device.safeArea = {static_cast<int16_t>(top), static_cast<int16_t>(right), static_cast<int16_t>(bottom),
                     static_cast<int16_t>(left)};
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  XpUiWifiLayout layout{};
  auto& b = layout.base;
  b.list.screen = {0, 0, device.width, device.height};
  b.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
            static_cast<int16_t>(safe.height)};
  const auto deviceSafe = device.safeRect();
  b.list.area = {deviceSafe.x, deviceSafe.y, deviceSafe.width, deviceSafe.height};
  b.list.font = fonts.bodyFontId;
  b.small_font = fonts.smallFontId;
  b.touch = mappedInputManager.hasTouch();
  b.fixed_font = UI_10_FONT_ID;
  b.help_font = SMALL_FONT_ID;
  layout.legacy_body_font = UI_12_FONT_ID;
  layout.language = static_cast<uint8_t>(I18N.getLanguage());
  layout.theme = GUI.homeThemeKind();
  *out = layout;
}
