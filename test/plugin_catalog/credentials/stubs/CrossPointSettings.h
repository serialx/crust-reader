#pragma once
#include <cstdint>
// The fields XP_PLUGIN_PHYSICAL reads.
struct Settings {
  uint8_t pluginsEnabled = 1;
  uint8_t pluginHubPromptHidden = 0;
};
inline Settings SETTINGS;
