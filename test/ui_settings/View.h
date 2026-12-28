#pragma once
#include <xp_ui_settings.h>

// Scene kinds exercised by the comparison painter. See xp_ui::settings::protocol.
enum {
  XP_UI_SETTINGS_ROOT = 0,
  XP_UI_SETTINGS_SECTION = 1,
  XP_UI_SETTINGS_REMAP = 4,
  XP_UI_SETTINGS_SYNC = 6,
  XP_UI_SETTINGS_LANGUAGE = 9,
  XP_UI_SETTINGS_STATUS_BAR = 10,
  XP_UI_SETTINGS_TIMEZONE = 11,
};

extern "C" uint8_t fixture_list_view(const XpUiListState*, const XpUiSettingsLayout*, const XpUiSettingsResources*,
                                     const XpUiBuffer*, XpUiListState*, XpUiScene*, XpUiSettingsHits*);
