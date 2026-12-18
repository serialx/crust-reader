#pragma once

#include <BlePageTurner.h>
#include <GfxRenderer.h>

#include <string>
#include <vector>

#include "SettingsUiActivity.h"

class MappedInputManager;

// Bluetooth page turner: switch it on, scan, pair a remote, forget one, and map page/chapter buttons.
// The radio and the remote belong to lib/BlePageTurner; this screen only asks it.
class BleSettingsActivity final : public SettingsUiActivity {
 public:
  explicit BleSettingsActivity(GfxRenderer& renderer, MappedInputManager& mappedInput)
      : SettingsUiActivity("BleSettings", renderer, mappedInput, XP_UI_SETTINGS_BLE) {}

  void onEnter() override;
  void loop() override;

 private:
  int listCount() const override { return static_cast<int>(rows.size()); }
  const SettingsUiRow* rowAt(int i) const override { return i >= 0 && i < listCount() ? &rows[i] : nullptr; }
  void activateIndex(int index) override;
  const char* headerTitle() const override;

  XpUiBleScreen screen{};
  uint32_t radioVisit = 0;
  uint8_t titleView = XP_UI_SETTINGS_BLE_VIEW_MENU;
  void onBackButton() override;
  void showView(uint8_t target);
  void refresh();
  void onRowLongPress(int index) override;
  void clearMapping(int index);

  // Written on the main loop under the render lock, read while painting on the render task.
  std::vector<SettingsUiRow> rows;
  std::vector<std::string> labels;
  std::string status;
  char mappingValues[8][24]{};
  const char* learningNote() const;
};
