#include <HalClock.h>
#include <I18n.h>
#include <TrustedTime.h>
#include <WiFi.h>
#include <esp_mac.h>
#include <xp_network_owner.h>

#include <string_view>

#include "CrossPointSettings.h"
#include "WifiSelectionActivity.h"
#include "activities/OwnedLegacyActivity.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"
#include "util/PluginEvents.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct WifiMutex {
  StaticSemaphore_t storage{};
  SemaphoreHandle_t handle = xSemaphoreCreateMutexStatic(&storage);
};
}  // namespace

const XpWifiMutex XP_WIFI_MUTEX = {
    []() -> void* { return makeUniqueNoThrow<WifiMutex>().release(); },
    [](void* p) { delete static_cast<WifiMutex*>(p); },
};

struct WifiPhysical {
  static const XpWifiBinding& binding(const void* o) { return *static_cast<const XpWifiBinding*>(o); }
  static WifiSelectionActivity& legacy(const void* o) {
    return *static_cast<WifiSelectionActivity*>(nativeActivity(binding(o).object));
  }
  struct Screen {
    GfxRenderer& renderer;
    MappedInputManager& mappedInput;
  };
  static Screen get(const void* o) {
    if (binding(o).reader) return {renderer, mappedInputManager};
    auto& activity = legacy(o);
    return {activity.renderer, activity.mappedInput};
  }
  static std::string_view view(XpAppText s) {
    return s.len ? std::string_view(reinterpret_cast<const char*>(s.data), s.len) : std::string_view();
  }
  static void screenFacts(void*, XpUiWifiLayout*);
  static void diagnostic(XpWifiDiagnostic, XpAppText, uint32_t);
  static constexpr XpWifiPhysical table() {
    return {[](void* o) -> uint8_t { return binding(o).reader || legacy(o).allowAutoConnect; },
            [](void* o, uint8_t acquire) {
              auto mutex =
                  binding(o).reader ? static_cast<WifiMutex*>(binding(o).object)->handle : legacy(o).resourceMutex;
              if (acquire)
                xSemaphoreTake(mutex, portMAX_DELAY);
              else
                xSemaphoreGive(mutex);
            },
            [](void* o) {
              if (!binding(o).reader) legacy(o).releaseResources();
            },
            screenFacts,
            [](void* o, const char* text, int32_t font, uint8_t bold, uint8_t lines, int16_t width) -> int32_t {
              auto& target = legacy(o).textTarget;
              target.setFont(3, font);
              freeink::ui::TextStyle style;
              style.font = 3;
              style.bold = bold;
              style.maxLines = lines;
              return freeink::ui::measureWrappedText(target, text, style, width).height;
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
            [](char out[16]) {
              IPAddress ip = WiFi.localIP();
              snprintf(out, 16, "%d.%d.%d.%d", ip[0], ip[1], ip[2], ip[3]);
            },
            [] {
#if defined(ENABLE_SERIAL_LOG) && LOG_LEVEL >= 2
              uint8_t connectedBssid[6] = {};
              WiFi.BSSID(connectedBssid);
              LOG_DBG("WIFI", "Connected BSSID: %02x:%02x:%02x:%02x:%02x:%02x, channel: %d, RSSI: %d dBm",
                      static_cast<unsigned>(connectedBssid[0]), static_cast<unsigned>(connectedBssid[1]),
                      static_cast<unsigned>(connectedBssid[2]), static_cast<unsigned>(connectedBssid[3]),
                      static_cast<unsigned>(connectedBssid[4]), static_cast<unsigned>(connectedBssid[5]),
                      WiFi.channel(), WiFi.RSSI());
#endif
            },
            []() -> uint8_t { return halClock.isAvailable(); },
            []() -> uint8_t { return SETTINGS.clockHasBeenSynced; },
            []() -> uint8_t { return halClock.syncFromNTP(); },
            [] { SETTINGS.clockHasBeenSynced = 1; },
            [] { trustedtime::startSync(); },
            [](void* o) { pluginevents::drain(&get(o).renderer); },
            diagnostic,
            [](void* o, uint8_t connected, XpAppText ssid, XpAppText ip) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
              auto& activity = legacy(o);
              using After = WifiSelectionActivity::PopupAfter;
              activity.returningToPopup = activity.popupAfter == After::AnyResult ||
                                          activity.popupAfter == (connected ? After::Connect : After::Cancel);
#endif
              ActivityResult result;
              result.isCancelled = !connected;
              if (connected) result.data = WifiResult{true, std::string(view(ssid)), std::string(view(ip))};
              legacy(o).setResult(std::move(result));
            }};
  }
};
const XpWifiPhysical XP_WIFI_PHYSICAL = WifiPhysical::table();
#if defined(CONFIG_IDF_TARGET_ESP32C3)
static_assert(sizeof(XpWifiPaintData) == 20);
static_assert(sizeof(XpWifiPhysical) == 104);
#endif

void WifiPhysical::screenFacts(void* object, XpUiWifiLayout* out) {
  const auto self = get(object);
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  freeink::ui::DeviceContext device;
  device.width = self.renderer.getScreenWidth();
  device.height = self.renderer.getScreenHeight();
  int top, right, bottom, left;
  self.renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  device.safeArea = {static_cast<int16_t>(top), static_cast<int16_t>(right), static_cast<int16_t>(bottom),
                     static_cast<int16_t>(left)};
  const auto safe = UITheme::getInstance().getScreenSafeArea(self.renderer, true, false);
  XpUiWifiLayout layout{};
  auto& b = layout.base;
  b.list.screen = {0, 0, device.width, device.height};
  b.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
            static_cast<int16_t>(safe.height)};
  const auto deviceSafe = device.safeRect();
  b.list.area = {deviceSafe.x, deviceSafe.y, deviceSafe.width, deviceSafe.height};
  b.list.font = fonts.bodyFontId;
  b.small_font = fonts.smallFontId;
  b.list.row_height = m.listRowHeight;
  b.list.row_gap = m.listRowGap;
  b.list.inset = m.listInset;
  b.list.padding = m.listSidePadding;
  b.list.scroll_width = m.listScrollWidth;
  b.list.radius = m.listRowRadius;
  b.list.selection = m.listSelectionStyle;
  b.list.scroll_left = m.listScrollSide;
  b.list.bold = m.listTitleBold;
  b.top_padding = m.topPadding;
  b.header_height = m.headerHeight;
  b.tab_height = m.tabBarHeight;
  b.spacing = m.verticalSpacing;
  b.side_padding = m.contentSidePadding;
  b.touch = self.mappedInput.hasTouch();
  b.fixed_font = UI_10_FONT_ID;
  b.help_font = SMALL_FONT_ID;
  layout.legacy_body_font = UI_12_FONT_ID;
  layout.popup_border = m.popupFrameThickness;
  layout.popup_radius = m.popupCornerRadius;
  layout.language = static_cast<uint8_t>(I18N.getLanguage());
  layout.theme = GUI.homeThemeKind();
  *out = layout;
}

void WifiPhysical::diagnostic(XpWifiDiagnostic event, XpAppText text, uint32_t bytes) {
  const char* label = text.len ? reinterpret_cast<const char*>(text.data) : "";
  switch (event) {
    case XP_WIFI_LOG_EXIT_START:
      LOG_DBG("WIFI", "Free heap at onExit start: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WIFI_LOG_SCAN_DELETE:
      LOG_DBG("WIFI", "Deleting WiFi scan...");
      break;
    case XP_WIFI_LOG_SCAN_DELETED:
      LOG_DBG("WIFI", "Free heap after scanDelete: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WIFI_LOG_EXIT_END:
      LOG_DBG("WIFI", "Free heap at onExit end: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WIFI_LOG_AUTO_ATTEMPT:
      LOG_DBG("WIFI", "Attempting saved network: %.*s", static_cast<int>(text.len), label);
      break;
    case XP_WIFI_LOG_SAVED:
      LOG_DBG("WiFi", "Using saved password for %.*s, length: %zu", static_cast<int>(text.len), label,
              static_cast<size_t>(bytes));
      break;
    case XP_WIFI_LOG_HIDDEN_SAVED:
      LOG_DBG("WiFi", "Using saved password for hidden network %.*s", static_cast<int>(text.len), label);
      break;
    case XP_WIFI_LOG_CONNECTED:
      LOG_DBG("WIFI", "Connected with saved/open credentials, completing immediately");
      break;
    case XP_WIFI_LOG_AUTO_FAILURE:
      LOG_DBG("WIFI", "Saved network failed: %.*s", static_cast<int>(text.len), label);
      break;
    case XP_WIFI_LOG_MANUAL:
      LOG_DBG("WIFI", "User requested manual network list");
      break;
    case XP_WIFI_LOG_SNAPSHOT_OOM:
      LOG_ERR("WIFI", "Cannot allocate %u snapshot bytes", static_cast<unsigned>(bytes));
      break;
    case XP_WIFI_LOG_SCENE_OOM:
      LOG_ERR("WIFI", "Cannot allocate %u scene bytes", static_cast<unsigned>(bytes));
      break;
    case XP_WIFI_LOG_INVALID_SCENE:
      LOG_ERR("RUI", "Invalid scene in %s", "WifiSelection");
      break;
  }
}
