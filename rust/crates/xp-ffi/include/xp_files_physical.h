#pragma once
#include "xp_app.h"
#include "xp_ui_home.h"

class HalFile;
class OptionPopup;

struct XpFilesGesture {
  int16_t x, y;
  bool touch, held, contact;
};

struct XpFilesPhysical {
  bool (*error)(HalFile*);
  bool (*rmdir)(const char*);
  void (*init)(OptionPopup*);
  void (*destroy)(OptionPopup*);
  void (*show)(OptionPopup*, const char*, const char* const*, int, int*);
  XpFilesGesture (*gesture)();
  void (*layout)(XpUiFileLayout*, bool*, bool*);
  void (*map)(const char**);
#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
  const uint8_t* masks[5];
#endif
#if FREEINK_DEVICE_X3
  const uint8_t* masks32[5];
#endif
};

static_assert(offsetof(XpFilesPhysical, map) == 7 * sizeof(uintptr_t));
#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
static_assert(offsetof(XpFilesPhysical, masks) == 8 * sizeof(uintptr_t));
#endif
#if FREEINK_DEVICE_X3
static_assert(offsetof(XpFilesPhysical, masks32) == 13 * sizeof(uintptr_t));
#endif
extern "C" const XpFilesPhysical XP_FILES_PHYSICAL;
