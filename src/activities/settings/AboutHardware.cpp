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

XpAboutHardware xp_settings_hardware() {
  XpAboutHardware out{};
  out.title = "About " CRUST_PRODUCT_NAME;
  out.device = BoardConfig::ACTIVE.name;
#if FREEINK_DEVICE_EEGO_A4
  out.eego = true;
  out.uidValid = HalSystem::getEegoUid(out.uid);
#endif
  out.version = CROSSPOINT_VERSION;
  out.model = ESP.getChipModel();
  out.revision = ESP.getChipRevision();
  out.flashBytes = ESP.getFlashChipSize();
  out.display = display.controllerName();
  out.controller = static_cast<uint8_t>(BoardConfig::ACTIVE.displayController);
#if FREEINK_DEVICE_PICCO
  out.picco = true;
  out.panel = display.panelName();
#endif
  out.width = BoardConfig::ACTIVE.displayWidth;
  out.height = BoardConfig::ACTIVE.displayHeight;
  out.touch = static_cast<uint8_t>(BoardConfig::ACTIVE.touch.controller);
  out.frontlight = Frontlight.present();
  out.rtc = halClock.isAvailable();
  out.tilt = halTiltSensor.isAvailable();
  esp_read_mac(out.mac, ESP_MAC_WIFI_STA);
  return out;
}

bool xp_settings_sd_usage(uint64_t* total, uint64_t* used) {
  *total = Storage.sdTotalBytes();
  return Storage.sdUsedBytes(*used);
}
