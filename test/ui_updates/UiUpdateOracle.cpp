#ifndef CROSSPOINT_UI_ORACLE
#error "Update fixtures are only for the local ui_oracle environment"
#endif
#include <I18n.h>
#include <Memory.h>

#include <string_view>

#include "activities/settings/UpdateCanvas.h"

extern "C" void xp_app_update_fixture(uint8_t kind, uint8_t);
// This loan is initialized before the Rust owner is published. Fixtures
// bypass enter/input/exit services, including every flash and network job.
extern "C" bool xp_update_fixture_data(UpdateCanvas* c, uint8_t kind, uint8_t) {
  if (kind == XP_UI_UPDATE_OTA) c->latest = "9.9.9";
  if (kind == XP_UI_UPDATE_CACHE) {
    c->clearedCount = 5;
    c->failedCount = 2;
  }
  return true;
}
bool uiUpdateOracleEnter(GfxRenderer&, MappedInputManager&, std::string_view selector) {
  if (!selector.starts_with("upd-")) return false;
  const auto last = selector.find_last_of('-');
  if (last == std::string_view::npos || last + 2 != selector.size()) return false;
  const int phase = selector.back() - '0';
  if (phase < 0 || phase > 7) return false;
  const auto kind = selector.substr(4, last - 4);
  if (kind == "ota")
    xp_app_update_fixture(XP_UI_UPDATE_OTA, phase);
  else if (kind == "sd")
    xp_app_update_fixture(XP_UI_UPDATE_SD, phase);
  else if (kind == "cache")
    xp_app_update_fixture(XP_UI_UPDATE_CACHE, phase);
  else if (kind == "font")
    xp_app_update_fixture(XP_UI_UPDATE_FONTS, phase);
  else
    return false;
  return true;
}
