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
extern "C" void xp_settings_set_timezone(const char* rule);

extern "C" {
XpSectionFacts xp_settings_facts();
const char* xp_settings_active_font();
void xp_settings_font_bound(const char*, bool, bool);
bool xp_settings_wifi_active();
void xp_settings_disconnect();
bool xp_settings_prepare_restart();
void xp_settings_restart();
bool xp_settings_calibrate();
const char* xp_settings_option(void*, unsigned);
void xp_settings_clear();
#ifndef ARDUINO
size_t xp_settings_finish_scan(void*);
bool xp_settings_plugin(void*, size_t, bool*, bool*, bool*);
void xp_settings_keep(void*, size_t, size_t);
XpPluginSubscriber* xp_settings_subscriptions(void*, size_t, XpPluginSubscriptionOps*);
void xp_settings_release_plugins(void*);
#endif
}

struct XpLanguages {
  const uint8_t* languages;
  uint8_t count, current;
};
struct XpAboutHardware {
  const char *title, *device, *version, *display, *panel, *model;
  uint32_t flashBytes, uid;
  uint16_t revision, width, height;
  uint8_t controller, touch, mac[6];
  bool frontlight, rtc, tilt, picco, eego, uidValid;
};
extern "C" void xp_settings_languages(XpLanguages* out);
extern "C" void xp_settings_apply_language(uint8_t value);
extern "C" XpAboutHardware xp_settings_hardware();
extern "C" bool xp_settings_sd_usage(uint64_t* total, uint64_t* used);
