#pragma once
#include "xp_ui.h"
#ifdef __cplusplus
extern "C" {
#endif

// List descriptors shared by native drawing, network and update screens.
typedef struct {
  const char *label, *subtitle, *value;
  uint32_t icon;
  uint8_t toggle, checked, enabled, reserved;
} XpUiSettingsRow;
typedef struct {
  void* context;
  uint8_t (*row)(void*, uint16_t, XpUiSettingsRow*);
  int32_t (*width)(void*, const char*, int32_t, uint8_t);
  int32_t (*height)(void*, const char*, int32_t, uint8_t, uint8_t, int16_t);
  int32_t (*line)(void*, int32_t);
  uint16_t count, reserved;
} XpUiSettingsResources;
// Layout flag bit 2 preserves KOReader's small labels on touch panels.
enum { XP_UI_SETTINGS_SMALL_LABELS_ON_TOUCH = 4 };
typedef struct {
  XpUiListStyle list;
  XpUiRect safe;
  int32_t small_font, fixed_font, help_font;
  int16_t top_padding, header_height, hints_height, spacing, tab_height, preview_height, side_padding;
  uint8_t kind, touch, flags, reserved;
} XpUiSettingsLayout;
typedef struct {
  XpUiRect first_row;
  int32_t first_index;
  uint32_t disabled;
  int16_t heights[32], gap;
  uint8_t count, uniform;
} XpUiSettingsHits;

enum {
  XP_UI_SETTINGS_SECTION_GENERAL = 0,
  XP_UI_SETTINGS_SECTION_DISPLAY = 1,
  XP_UI_SETTINGS_SECTION_READER = 2,
  XP_UI_SETTINGS_SECTION_CONTROLS = 3,
  XP_UI_SETTINGS_SECTION_LIBRARY = 4,
  XP_UI_SETTINGS_SECTION_NETWORK = 5,
  XP_UI_SETTINGS_SECTION_COUNT = 6,
};
#ifdef __cplusplus
}
#endif
