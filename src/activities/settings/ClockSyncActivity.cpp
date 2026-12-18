#include "ClockSyncActivity.h"

#include <GfxRenderer.h>
#include <HalClock.h>
#include <I18n.h>
#include <Logging.h>
#include <WiFi.h>

#include <cstdio>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "SilentRestart.h"
#include "activities/network/WifiSelectionActivity.h"
#include "components/UITheme.h"
#include "fontIds.h"

void ClockSyncActivity::onEnter() {
  SettingsUiActivity::onEnter();
  if (!hasUiStorage()) return;
  selectIndex(0);
  syncedTime[0] = '\0';

  if (WiFi.status() == WL_CONNECTED) {
    requestUpdate();
    return;
  }

  shouldTearDownWifiOnExit = true;
  launchWifiSelection();
}

void ClockSyncActivity::onExit() {
  SettingsUiActivity::onExit();

  if (shouldTearDownWifiOnExit && WiFi.getMode() != WIFI_MODE_NULL) {
    WiFi.disconnect(false);
    delay(30);
    silentRestart();
  }
}

void ClockSyncActivity::launchWifiSelection() {
  LOG_INF("CLK", "Manual sync requested without WiFi, launching WiFi selection");
  startActivityForResult(
      std::make_unique<WifiSelectionActivity>(renderer, mappedInput, WifiSelectionActivity::PopupAfter::Cancel),
      [this](const ActivityResult& result) { onWifiSelectionComplete(result.isCancelled); });
}

void ClockSyncActivity::onWifiSelectionComplete(const bool cancelled) {
  if (xp_ui_settings_menu_edit(XP_UI_SETTINGS_WIFI_RETURN, 0, cancelled, nullptr).kind == XP_UI_CANCEL) {
    LOG_INF("CLK", "WiFi selection cancelled before manual clock sync");
    finish();
    return;
  }

  selectIndex(0);
  requestUpdate();
}

void ClockSyncActivity::runSync() {
  const bool connected = WiFi.status() == WL_CONNECTED;
  if (!connected) LOG_INF("CLK", "Manual sync requested but WiFi is not connected after selection");
  const auto result = xp_ui_settings_menu_edit(XP_UI_SETTINGS_SYNC, 0, connected, nullptr);
  if (result.kind == XP_UI_SETTINGS_COMMIT) {
    char buf[9];
    if (halClock.formatTime(buf, sizeof(buf), SETTINGS.clockFormat == 1)) {
      snprintf(syncedTime, sizeof(syncedTime), "%s", buf);
    }
  }
  selectIndex(result.value);
  requestUpdate();
}

void ClockSyncActivity::loop() {
  XpUiInput input{};
  input.pressed = mappedInput.wasPressed(MappedInputManager::Button::Back) ? XP_UI_BACK : 0;
  int x = 0, y = 0;
  if (mappedInput.wasScreenTapped(x, y)) {
    input.touch_flags = XP_UI_TOUCH_RELEASED;
    input.touch_x = x;
    input.touch_y = y;
  }
  const auto effect = xp_ui_settings_sync_update(selectedIndex(), &input);
  if (effect.kind == 4) {
    requestUpdateAndWait();
    runSync();
  } else if (effect.kind == XP_UI_CANCEL)
    finish();
}

const SettingsUiRow* ClockSyncActivity::rowAt(int index) const {
  if (index < 0 || index >= 4) return nullptr;
  static constexpr StrId titles[] = {StrId::STR_CLOCK_SYNCING, StrId::STR_CLOCK_SYNC_OK, StrId::STR_CLOCK_SYNC_NO_WIFI,
                                     StrId::STR_CLOCK_SYNC_FAIL};
  row = {};
  row.label = I18N.get(titles[index]);
  switch (index) {
    case 1:
      row.value = currentTime[0] ? currentTime : nullptr;
      break;
    case 2:
      row.value = tr(STR_CLOCK_SYNC_NO_WIFI_HINT);
      break;
    case 3:
      row.value = tr(STR_CHECK_SERIAL_OUTPUT);
      break;
  }
  return &row;
}
void ClockSyncActivity::prepareRows() {
  currentTime[0] = '\0';
  if (syncedTime[0]) snprintf(currentTime, sizeof(currentTime), "%s %s", tr(STR_CURRENT_TIME), syncedTime);
}
MappedInputManager::Labels ClockSyncActivity::footerLabels() const {
  return mappedInput.mapLabels(tr(STR_BACK), "", "", "");
}
