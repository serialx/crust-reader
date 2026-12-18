#include "ClockSettingsActivity.h"

#include <GfxRenderer.h>
#include <HalClock.h>
#include <I18n.h>
#include <Logging.h>
#include <Memory.h>

#include <memory>

#include "ClockSyncActivity.h"
#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "TimezonePickerActivity.h"
#include "components/UITheme.h"
#include "util/Timezones.h"

namespace fui = freeink::ui;

namespace {
enum MenuItem {
  ITEM_TIMEZONE = 0,
  ITEM_DST,
  ITEM_FORMAT,
  ITEM_SHOW_ON_HOME,
  ITEM_SYNC,
};
static_assert(static_cast<int>(ITEM_TIMEZONE) == XP_UI_SETTINGS_CLOCK_TIMEZONE);
static_assert(static_cast<int>(ITEM_DST) == XP_UI_SETTINGS_CLOCK_DST);
static_assert(static_cast<int>(ITEM_FORMAT) == XP_UI_SETTINGS_CLOCK_FORMAT);
static_assert(static_cast<int>(ITEM_SHOW_ON_HOME) == XP_UI_SETTINGS_CLOCK_SHOW_ON_HOME);
static_assert(static_cast<int>(ITEM_SYNC) == XP_UI_SETTINGS_CLOCK_SYNC);

const StrId menuNames[ClockSettingsActivity::ITEM_COUNT] = {
    StrId::STR_TIMEZONE,        StrId::STR_CLOCK_DST,      StrId::STR_CLOCK_FORMAT,
    StrId::STR_CLOCK_IN_HEADER, StrId::STR_CLOCK_SYNC_NOW,
};

const StrId dstNames[CrossPointSettings::CLOCK_DST_MODE_COUNT] = {StrId::STR_CLOCK_DST_AUTO, StrId::STR_STATE_ON,
                                                                  StrId::STR_STATE_OFF};
}  // namespace

ClockSettingsActivity::ClockSettingsActivity(GfxRenderer& renderer, MappedInputManager& mappedInput)
    : SettingsUiActivity("ClockSettings", renderer, mappedInput, XP_UI_SETTINGS_CLOCK) {}

void ClockSettingsActivity::onEnter() {
  SettingsUiActivity::onEnter();
  if (!hasUiStorage()) return;
  for (int i = 0; i < ITEM_COUNT; i++) {
    rowItems_[i].label = I18N.get(menuNames[i]);
    rowItems_[i].actionValue = static_cast<int16_t>(i);
  }
}

const char* ClockSettingsActivity::headerTitle() const { return tr(STR_CLOCK); }

void ClockSettingsActivity::activateIndex(const int index) {
  selectIndex(index);
  static constexpr uint8_t CrossPointSettings::* fields[ITEM_COUNT] = {nullptr, &CrossPointSettings::clockDst,
                                                                       &CrossPointSettings::clockFormat,
                                                                       &CrossPointSettings::clockShowInHeader, nullptr};
  if (index < 0 || index >= ITEM_COUNT) return;
  const auto field = fields[index];
  const auto edit = xp_ui_settings_menu_edit(XP_UI_SETTINGS_CLOCK, index, field ? SETTINGS.*field : 0, nullptr);
  if (edit.kind == XP_UI_SETTINGS_OPEN) {
    if (edit.value == ITEM_TIMEZONE) {
      if (auto activity = makeUniqueNoThrow<TimezonePickerActivity>(renderer, mappedInput)) {
        startActivityForResult(std::move(activity), nullptr);
      } else {
        LOG_ERR("CLKSET", "OOM: TimezonePickerActivity");
      }
    } else if (auto activity = makeUniqueNoThrow<ClockSyncActivity>(renderer, mappedInput)) {
      startActivityForResult(std::move(activity), nullptr);
    } else {
      LOG_ERR("CLKSET", "OOM: ClockSyncActivity");
    }
    return;
  }
  if (edit.kind != XP_UI_SETTINGS_SAVE_VALUE || !field) return;
  SETTINGS.*field = edit.value;
  if (index == ITEM_DST) timezones::applyToClock();
  SETTINGS.saveToFile();
  requestUpdate();
}

void ClockSettingsActivity::prepareRows() {
  rowItems_[ITEM_TIMEZONE].value = timezones::table()[timezones::activeIndex()].name;
  const uint8_t dst = SETTINGS.clockDst < CrossPointSettings::CLOCK_DST_MODE_COUNT ? SETTINGS.clockDst : uint8_t{0};
  rowItems_[ITEM_DST].value = I18N.get(dstNames[dst]);
  rowItems_[ITEM_FORMAT].value = SETTINGS.clockFormat == 1 ? tr(STR_CLOCK_FORMAT_12H) : tr(STR_CLOCK_FORMAT_24H);
  setCheckboxRow(rowItems_[ITEM_SHOW_ON_HOME], SETTINGS.clockShowInHeader);
  // The sync row's value is the current time itself: it confirms the sync,
  // previews format/zone changes, and reads "Not Set" until the first sync.
  rowItems_[ITEM_SYNC].value =
      SETTINGS.clockHasBeenSynced && halClock.formatTime(syncTime_, sizeof(syncTime_), SETTINGS.clockFormat == 1)
          ? syncTime_
          : tr(STR_NOT_SET);
}
