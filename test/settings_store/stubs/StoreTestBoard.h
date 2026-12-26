#pragma once
// The board that the persistence tests read and write settings for. The class
// under test is the live CrossPointSettings; test/settings_table checks the
// real facts of each board.
#include <xp_settings_table.h>

#include "BoardConfig.h"
#include "CrossPointSettings.h"

namespace store_test {
inline uint32_t facts = 0;
constexpr uint32_t bit(XpSettingsBoard fact) { return 1u << fact; }
}  // namespace store_test

uint8_t* xp_settings_record() { return &SETTINGS.vibration; }
XpSettingsProbes xp_settings_board() {
  using store_test::bit;
  constexpr auto touch = bit(XP_SETTINGS_TOUCH) | bit(XP_SETTINGS_HOME_KEY);
  const auto bits = store_test::facts | bit(XP_SETTINGS_DOUBLE_CLICK) | bit(XP_SETTINGS_COVER_GRID) |
                    bit(XP_SETTINGS_FRONT_KEYS) | (store_test::hasHome ? touch : 0);
  XpSettingsProbes probes{};
  for (unsigned i = 0; i <= XP_SETTINGS_CLOCK; ++i) probes.present[i] = (bits >> i) & 1;
  return probes;
}
void xp_settings_plugins_begin(void*, const char* const*, XpPluginLocationOps* ops) {
  // A card without plugin folders.
  *ops = {};
  ops->root = [](void*, size_t) { return false; };
}
void xp_settings_plugins_end(void*) {}
