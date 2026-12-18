#pragma once
#include "xp_app.h"

// The render lock covers the renderer, HAL state and icon mask for this paint.
typedef struct {
  int32_t title_font, label_font;
  int16_t left, right, corner, offset, top, height, content_strip, padding;
  uint8_t align, underline;
  bool show_percent, twelve;
  const uint8_t* back;
} XpHeaderFacts;

typedef struct {
  void (*facts)(void*, XpHeaderFacts*, XpUiRect* list_bounds);
  XpHalBattery* (*battery)(XpHalBatteryServices*, bool*);
  bool (*charging)(void);
  XpHalClock* (*clock)(XpHalClockServices*);
  void (*local)(int64_t, uint8_t*, uint8_t*);
  void (*hit)(XpUiRect);
} XpHeaderServices;

#ifdef __cplusplus
extern "C" {
#endif
extern const XpHeaderServices XP_HEADER_SERVICES;
#ifdef __cplusplus
}
#endif
