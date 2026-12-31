#pragma once
#include "xp_app.h"
#include "xp_ui_home.h"

class OptionPopup;

struct XpFilesGesture {
  int16_t x, y;
  bool touch, held, contact;
};

extern "C" void xp_browser_popup_init(OptionPopup* widget);
extern "C" void xp_browser_popup_destroy(OptionPopup* widget);
extern "C" void xp_browser_popup_show(OptionPopup* widget, const char* subject, const char* const* options, int count,
                                      int* selected);
extern "C" XpFilesGesture xp_browser_gesture();
#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
extern "C" const uint8_t* xp_browser_mask(uint8_t id, uint16_t size);
#endif
