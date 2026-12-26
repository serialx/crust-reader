#include <cstdint>
#include <cstdio>

#define FREEINK_BAND_ONLY 1
#define LOG_DBG(...) ((void)0)
#define WIFI_MODE_NULL 0

static unsigned sample;
static unsigned disconnects, promotions;
extern "C" void set_sample(unsigned n) { sample = n; }
struct {
  unsigned getMode() { return sample % 3; }
  void disconnect(bool off) { disconnects += off ? 2 : 1; }
} WiFi;
struct {
  bool hasToggleSwitch() { return sample >= 256; }
} gpio;
struct {
  uint8_t brightness() { return sample; }
  uint8_t warmth() { return value; }
  bool hasColorTemperature() { return sample % 3; }
  void writeWarmth(uint8_t level) { value = level; }
  uint8_t value = 0;
} Frontlight;
struct {
  bool hasTouch() { return sample & 1; }
} mappedInputManager;
struct HalDisplay {
  enum { FULL_REFRESH = 7 };
};
struct {
  int getOrientation() { return sample & 3; }
  void promoteNextRefresh(int mode) { promotions += mode; }
} renderer;
extern "C" unsigned counts() { return promotions * 1000 + disconnects; }

#ifdef LEGACY
struct CrossPointSettings {
  enum { SLIDE_SWITCH_FRONTLIGHT, SLIDE_SWITCH_NIGHT_MODE, SLIDE_SWITCH_TOUCH_CONTROLS };
  struct {
    uint8_t enabled;
  } ble;
  uint8_t screenInverted, orientation, touchReaderControls, frontlightBrightness, frontlightWarmth, frontlightOn;
} SETTINGS;
bool slideSwitchOwns(int action) { return gpio.hasToggleSwitch() && (sample & 255) == unsigned(action); }
bool slideSwitchOwnsLight() { return slideSwitchOwns(0); }
#include "original.inc"
int main() {
  const auto& io = XP_FRONTLIGHT_PANEL;
  for (unsigned n = 0; n < 512; ++n) {
    set_sample(n);
    PanelFields f{};
    io.fields(&f);
    const bool radio = disconnect();
    io.setWarmth(n % 101);
    io.promote();
    printf("%d%d%d %d %d %d %d %d %d %u\n", f.switchLight, f.switchNight, f.switchTouch, radio, io.hasWarmth(),
           io.hasTouch(), io.orientation(), io.brightness(), io.warmth(), counts());
  }
  char format[128], label[32];
  while (fgets(format, sizeof(format), stdin)) {
    for (unsigned v = 0; v <= 255; ++v) {
      number(label, format, v);
      puts(label);
    }
  }
}
#else
#include "current.inc"
#endif
