#include <BoardConfig.h>
#include <Branding.h>
#include <GfxRenderer.h>
#include <HalClock.h>
#include <HalDisplay.h>
#include <HalFrontlight.h>
#include <HalStorage.h>
#include <HalSystem.h>
#include <HalTiltSensor.h>
#include <esp_mac.h>
#include <xp_section.h>

#include <cstdio>

namespace {
// Chip part numbers, not user prose — deliberately untranslated.
const char* displayControllerName(const BoardConfig::DisplayController c) {
  switch (c) {
    case BoardConfig::DisplayController::SSD1677:
      return "SSD1677";
    case BoardConfig::DisplayController::UC8253:
      return "UC8253";
    case BoardConfig::DisplayController::ED2208:
      return "ED2208";
    case BoardConfig::DisplayController::LgfxEpd:
      return "LovyanGFX EPD";
    case BoardConfig::DisplayController::IT8951:
      return "IT8951";
    case BoardConfig::DisplayController::UC8279:
      return "UC8279";
    case BoardConfig::DisplayController::UC8179:
      return "UC8179";
    case BoardConfig::DisplayController::UC8279C:
      return "UC8279C";
  }
  return "?";
}

const char* touchControllerName(const BoardConfig::TouchController c) {
  switch (c) {
    case BoardConfig::TouchController::None:
      return nullptr;
    case BoardConfig::TouchController::Chsc6x:
      return "CHSC6X";
    case BoardConfig::TouchController::Gt911:
      return "GT911";
    case BoardConfig::TouchController::Ft5x06:
      return "FT5x06";
    case BoardConfig::TouchController::Ft6336u:
      return "FT6336U";
    case BoardConfig::TouchController::Gslx680:
      return "GSLX680";
    case BoardConfig::TouchController::Cst816s:
      return "CST816S";
    case BoardConfig::TouchController::Tma525c:
      return "TMA525C";
  }
  return "?";
}
}  // namespace

void xp_settings_hardware(XpAboutHardware* out) {
  *out = {};
  out->title = "About " CRUST_PRODUCT_NAME;
  out->device = BoardConfig::ACTIVE.name;
#if FREEINK_DEVICE_EEGO_A4
  uint32_t uid = 0;
  if (HalSystem::getEegoUid(uid)) {
    snprintf(out->uid, sizeof(out->uid), "%lu", static_cast<unsigned long>(uid));
  } else {
    snprintf(out->uid, sizeof(out->uid), "Error.");
  }
#endif
  out->version = CROSSPOINT_VERSION;
  snprintf(out->chip, sizeof(out->chip), "%s rev %u", ESP.getChipModel(), static_cast<unsigned>(ESP.getChipRevision()));
  snprintf(out->flash, sizeof(out->flash), "%u MB", static_cast<unsigned>(ESP.getFlashChipSize() / (1024u * 1024u)));
  const char* live = display.controllerName();
  out->display = live ? live : displayControllerName(BoardConfig::ACTIVE.displayController);
#if FREEINK_DEVICE_PICCO
  const char* panel = display.panelName();
  out->panel = panel ? panel : "Unknown";
#endif
  snprintf(out->resolution, sizeof(out->resolution), "%ux%u", static_cast<unsigned>(BoardConfig::ACTIVE.displayWidth),
           static_cast<unsigned>(BoardConfig::ACTIVE.displayHeight));
  const char* touch = touchControllerName(BoardConfig::ACTIVE.touch.controller);
  out->touch = touch ? touch : "No";
  out->frontlight = Frontlight.present();
  out->rtc = halClock.isAvailable();
  out->tilt = halTiltSensor.isAvailable();
  uint8_t mac[6] = {};
  esp_read_mac(mac, ESP_MAC_WIFI_STA);
  snprintf(out->mac, sizeof(out->mac), "%02X:%02X:%02X:%02X:%02X:%02X", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]);
}

bool xp_settings_sd_usage(uint64_t* total, uint64_t* used) {
  *total = Storage.sdTotalBytes();
  return Storage.sdUsedBytes(*used);
}
