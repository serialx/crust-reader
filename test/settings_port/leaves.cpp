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

#include "current.inc"
