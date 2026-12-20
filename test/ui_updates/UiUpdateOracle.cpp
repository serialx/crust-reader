#ifndef CROSSPOINT_UI_ORACLE
#error "Update fixtures are only for the local ui_oracle environment"
#endif
#include <I18n.h>
#include <Memory.h>

#include <string_view>

#include "activities/settings/UpdateCanvas.h"

extern "C" void xp_app_update_fixture(uint8_t kind, uint8_t phase);
// This loan is initialized before the Rust owner is published. Fixtures
// bypass enter/input/exit services, including every flash and network job.
extern "C" bool xp_update_fixture_data(UpdateCanvas* c, uint8_t kind, uint8_t phase) {
  if (kind == XP_UI_UPDATE_OTA) c->latest = "9.9.9";
  if (kind == XP_UI_UPDATE_SD || (kind == XP_UI_UPDATE_OTA && phase == 5))
    c->errorMessage_ = tr(STR_FIRMWARE_WRONG_DEVICE);
  if (kind == XP_UI_UPDATE_CACHE) {
    c->clearedCount = 5;
    c->failedCount = 2;
  }
  if (kind == XP_UI_UPDATE_FONTS) {
    constexpr char strings[] = "\0Fixture family\0A synthetic font family description\0Latin\0";
    c->stringArena_ = makeUniqueNoThrow<char[]>(sizeof(strings));
    if (!c->stringArena_) return false;
    memcpy(c->stringArena_.get(), strings, sizeof(strings));
    c->families_ = {{1, 16, 0, 2, 2048, 1, false, false}, {1, 16, 0, 2, 2048, 1, true, false}};
    c->scriptGroupLabels_ = {52};
    c->filteredIndices_ = {0, 1};
    c->errorMessage_ = "Fixture transfer error";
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
