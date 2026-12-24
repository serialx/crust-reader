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
  bool (*open)(HalFile*, const char*, HalFile*);
  void (*close)(HalFile*);
  bool (*directory)(HalFile*);
  void (*rewind)(HalFile*);
  size_t (*position)(HalFile*);
  bool (*error)(HalFile*);
  bool (*seek)(HalFile*, size_t);
  size_t (*name)(HalFile*, char*, size_t);
  void (*sort)(const char**, size_t);
  bool (*hidden)();
  bool (*rmdir)(const char*);
  void (*changed)(const char*);
  void (*init)(OptionPopup*);
  void (*destroy)(OptionPopup*);
  void (*show)(OptionPopup*, const char*, const char* const*, int, int*);
  XpFilesGesture (*gesture)(bool, bool, uint8_t);
  void (*layout)(XpUiFileLayout*, bool*, bool*);
  void (*map)(const char**);
  uint8_t (*icon)(const char*, int16_t*);
#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
  const uint8_t* masks[5];
#endif
#if FREEINK_DEVICE_X3
  const uint8_t* masks32[5];
#endif
};

extern "C" const XpFilesPhysical XP_FILES_PHYSICAL;
