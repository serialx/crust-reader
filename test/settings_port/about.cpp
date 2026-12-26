#include <cstdint>
#include <cstdio>

#define CROSSPOINT_VERSION "version"
#define ESP_MAC_WIFI_STA 0
static unsigned sample;

namespace BoardConfig {
#include "controllers.inc"
struct {
  const char* name = "device";
  uint16_t displayWidth, displayHeight;
  DisplayController displayController;
  struct {
    TouchController controller;
  } touch;
} ACTIVE;
}  // namespace BoardConfig

extern "C" void selectSample(unsigned n) {
  using namespace BoardConfig;
  sample = n;
  ACTIVE.displayWidth = n ? n * 79U : 65535;
  ACTIVE.displayHeight = n ? n * 23U : 65535;
  ACTIVE.displayController = static_cast<DisplayController>(n);
  ACTIVE.touch.controller = static_cast<TouchController>(n);
}
namespace HalSystem {
bool getEegoUid(uint32_t& uid) {
  uid = UINT32_MAX - sample;
  return sample % 2 == 0;
}
}  // namespace HalSystem
struct {
  const char* getChipModel() { return sample % 3 ? "ESP32-C3" : "123456789012345678901234567890123"; }
  uint16_t getChipRevision() { return UINT16_MAX - sample; }
  uint32_t getFlashChipSize() { return sample * 65537U * 1123U; }
} ESP;
struct {
  const char* controllerName() { return sample >= 256 ? "live" : nullptr; }
  const char* panelName() { return sample % 2 ? "panel" : nullptr; }
} display;
struct {
  bool present() { return sample & 1; }
  bool isAvailable() { return sample & 2; }
} Frontlight, halClock, halTiltSensor;
struct {
  uint64_t sdTotalBytes() { return 1; }
  bool sdUsedBytes(uint64_t&) { return false; }
} Storage;
void esp_read_mac(uint8_t* mac, int) {
  for (unsigned i = 0; i < 6; ++i) mac[i] = sample + i;
}

#ifdef LEGACY
#include "AboutHardware.cpp.txt"
int main() {
  for (unsigned n = 0; n < 512; ++n) {
    selectSample(n);
    XpAboutHardware h;
    xp_settings_hardware(&h);
    printf("%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%d%d%d\n", h.title, h.device, h.version, h.display, h.panel ? h.panel : "",
           h.touch, h.chip, h.flash, h.resolution, h.mac, h.uid, h.frontlight, h.rtc, h.tilt);
  }
}
#else
#include "../../src/activities/settings/AboutHardware.cpp"
#endif
