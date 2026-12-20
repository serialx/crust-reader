#pragma once
#include <array>

#include "xp_ffi.h"
#include "xp_plugin.h"

// The field addresses point into the process-wide settings singleton.
// Labels and dictionary names remain valid through release of the schema.
// All sampling and publication is serialized by the section's render lock.
struct XpSectionDescriptor {
  uint8_t category, field;
  bool text;
  uint8_t control;
  bool theme;
};
struct XpSectionField {
  uint8_t* value;
  const uint16_t* labels;
  uint16_t name;
  uint8_t kind, count, minimum, maximum, step, codeOffset;
};
struct XpSectionSchema {
  const XpSectionDescriptor* descriptors;
  const XpSectionField* fields;
  size_t count, dictionaries;
  const uint8_t* codes;
};
struct XpSectionFacts {
  uint8_t *screen, *resume, *minutes, *plugins, *promptHidden, *metadata;
  char *dictionary, *uiFont;
  const uint16_t* actionLabels;
  const uint16_t* titles;
  int32_t fonts[3];
  uint16_t calibration, prompt, measuring;
  uint8_t caps;
  bool touch, footnotes, edgeButtons;
  struct {
    uint8_t* front[4];
    uint16_t* layouts;
    std::array<uint8_t, 4> order;
    uint8_t language, theme;
    int16_t padding;
  } buttons;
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
  void* (*open)(XpDictionaryRegistry*);
  bool (*collect)(void*, XpSectionSchema*);
  const char* (*folder)(const void*, size_t);
  void (*close)(void*);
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

struct XpMenuFields {
  uint8_t* gestures[3];
  uint8_t* status[8];
  uint8_t* storedLanguage;
  const uint8_t* languages;
  uint8_t count, current;
};
struct XpAboutHardware {
  const char *title, *device, *version, *display, *panel, *touch;
  char chip[32], flash[16], resolution[16], mac[18], uid[12];
  bool frontlight, rtc, tilt;
};
extern "C" void xp_settings_menu_fields(XpMenuFields* out);
extern "C" void xp_settings_apply_language(uint8_t value);
extern "C" void xp_settings_hardware(XpAboutHardware* out);
extern "C" bool xp_settings_sd_usage(uint64_t* total, uint64_t* used);
