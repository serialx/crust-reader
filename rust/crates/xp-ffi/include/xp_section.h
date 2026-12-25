#pragma once
#include <array>

#include "xp_ffi.h"
#include "xp_plugin.h"

// Sampled by the loop task for one screen. The settings themselves are in
// xp_settings_table.h.
struct XpSectionFacts {
  int32_t fonts[3];
  bool edgeButtons;
  struct {
    std::array<uint8_t, 4> order;
    uint8_t language, theme;
    int16_t padding;
  } buttons;
  // Title, prompt and progress text of the EEGO A4 display calibration. Zero
  // on other boards, whose builds do not have these strings.
  uint16_t calibration[3];
};
struct TimezoneInfo;
struct XpClockFields {
  const TimezoneInfo* zones;
  uint8_t *timezone, *dst, *format, *header;
  const uint8_t* synced;
  uint8_t count, active;
};
extern "C" void xp_settings_clock_fields(XpClockFields* out);
extern "C" void xp_settings_clock_apply();

struct XpSectionPhysical {
  void (*facts)(XpSectionFacts*);
  void (*number)(char*, const char*, unsigned);
  const char* (*activeFont)();
  void (*fontBound)(const char*, bool, bool);
  bool (*disconnect)();
  bool (*prepareRestart)();
  void (*restart)();
  bool (*calibrate)();
  const char* (*option)(void*, unsigned);
  void (*clear)();
  void (*scan)(void*, const char* const*, XpPluginLocationOps*);
  size_t (*finishScan)(void*);
  bool (*plugin)(void*, size_t, bool*, bool*, bool*);
  void (*keep)(void*, size_t, size_t);
  XpPluginSubscriber* (*subscriptions)(void*, size_t, XpPluginSubscriptionOps*);
  void (*releasePlugins)(void*);
};

extern "C" const XpSectionPhysical XP_SECTION_PHYSICAL;

struct XpLanguages {
  const uint8_t* languages;
  uint8_t count, current;
};
struct XpAboutHardware {
  const char *title, *device, *version, *display, *panel, *touch;
  char chip[32], flash[16], resolution[16], mac[18], uid[12];
  bool frontlight, rtc, tilt;
};
extern "C" void xp_settings_languages(XpLanguages* out);
extern "C" void xp_settings_apply_language(uint8_t value);
extern "C" void xp_settings_hardware(XpAboutHardware* out);
extern "C" bool xp_settings_sd_usage(uint64_t* total, uint64_t* used);
