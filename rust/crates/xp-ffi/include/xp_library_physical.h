#pragma once
#include "xp_app.h"
#include "xp_library_list.h"
#include "xp_ui_home.h"

class OptionPopup;

struct XpLibraryHeader {
  XpUiReaderControl headerControls[3];
  uint8_t headerCount;
#if FREEINK_BAND_ONLY
  alignas(uintptr_t) unsigned char scratch[96 * sizeof(uintptr_t)];
#else
  alignas(uintptr_t) unsigned char scratch[516 * sizeof(uintptr_t)];
#endif
};
struct XpLibraryBinding {
  XpLibraryHeader* header;
  const void* window;
};
struct XpLibraryPhysical {
  void (*init)(HalFile*);
  void (*close)(HalFile*);
  void (*destroy)(HalFile*);
  bool (*metadata)();
  bool (*enter)(int16_t);
  void (*show)(OptionPopup*, const char*, const char*, const char* const*, int, int*);
  void (*layout)(XpUiLibraryLayout*);
  void (*position)(char*, const char*, int, int);
  void (*page)(uint16_t, const char*);
  void (*summary)(const XpLibraryStats*, bool);
#if !FREEINK_BAND_ONLY
  void (*draw)(const XpUiCommand*, XpUiRect, const char*, XpLibraryHeader*);
#endif
};
static_assert(offsetof(XpLibraryPhysical, page) == 8 * sizeof(uintptr_t));
static_assert(offsetof(XpLibraryPhysical, summary) == 9 * sizeof(uintptr_t));
#if !FREEINK_BAND_ONLY
static_assert(offsetof(XpLibraryPhysical, draw) == 10 * sizeof(uintptr_t));
#endif
extern "C" const XpLibraryPhysical XP_LIBRARY_PHYSICAL;
