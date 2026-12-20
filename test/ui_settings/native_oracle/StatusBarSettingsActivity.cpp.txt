#include "StatusBarSettingsActivity.h"

#include <GfxRenderer.h>
#include <HalClock.h>
#include <I18n.h>

#include <cstring>
#include <memory>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "fontIds.h"

namespace fui = freeink::ui;

namespace {
// Menu items in their natural order. The clock position entry is appended only
// when the RTC probe found hardware; time, zone, and format live in Settings >
// System > Clock.
enum MenuItem {
  ITEM_CHAPTER_PAGE_COUNT = 0,
  ITEM_BOOK_PROGRESS_PERCENTAGE,
  ITEM_PROGRESS_BAR,
  ITEM_PROGRESS_BAR_THICKNESS,
  ITEM_TITLE,
  ITEM_BATTERY,
  ITEM_XTC_STATUS_BAR,
  ITEM_CLOCK,  // RTC boards only
  ITEM_COUNT
};
static_assert(static_cast<int>(ITEM_CHAPTER_PAGE_COUNT) == XP_UI_SETTINGS_STATUS_CHAPTER_PAGE_COUNT);
static_assert(static_cast<int>(ITEM_BOOK_PROGRESS_PERCENTAGE) == XP_UI_SETTINGS_STATUS_BOOK_PROGRESS_PERCENTAGE);
static_assert(static_cast<int>(ITEM_PROGRESS_BAR) == XP_UI_SETTINGS_STATUS_PROGRESS_BAR);
static_assert(static_cast<int>(ITEM_PROGRESS_BAR_THICKNESS) == XP_UI_SETTINGS_STATUS_PROGRESS_BAR_THICKNESS);
static_assert(static_cast<int>(ITEM_TITLE) == XP_UI_SETTINGS_STATUS_TITLE);
static_assert(static_cast<int>(ITEM_BATTERY) == XP_UI_SETTINGS_STATUS_BATTERY);
static_assert(static_cast<int>(ITEM_XTC_STATUS_BAR) == XP_UI_SETTINGS_STATUS_XTC_STATUS_BAR);
static_assert(static_cast<int>(ITEM_CLOCK) == XP_UI_SETTINGS_STATUS_CLOCK);

constexpr int BASE_MENU_ITEMS = ITEM_CLOCK;  // Items shown on every device
constexpr int FULL_MENU_ITEMS = ITEM_COUNT;  // Items shown when RTC is available
static_assert(FULL_MENU_ITEMS == StatusBarSettingsActivity::MAX_STATUS_BAR_ITEMS,
              "keep StatusBarSettingsActivity::MAX_STATUS_BAR_ITEMS in sync with ITEM_COUNT");

const StrId menuNames[FULL_MENU_ITEMS] = {
    StrId::STR_CHAPTER_PAGE_COUNT,
    StrId::STR_BOOK_PROGRESS_PERCENTAGE,
    StrId::STR_PROGRESS_BAR,
    StrId::STR_PROGRESS_BAR_THICKNESS,
    StrId::STR_TITLE,
    StrId::STR_BATTERY,
    StrId::STR_XTC_STATUS_BAR,
    StrId::STR_CLOCK,
};

constexpr int PROGRESS_BAR_ITEMS = 3;
const StrId progressBarNames[PROGRESS_BAR_ITEMS] = {StrId::STR_BOOK, StrId::STR_CHAPTER, StrId::STR_HIDE};

constexpr int PROGRESS_BAR_THICKNESS_ITEMS = 3;
const StrId progressBarThicknessNames[PROGRESS_BAR_THICKNESS_ITEMS] = {
    StrId::STR_PROGRESS_BAR_THIN, StrId::STR_PROGRESS_BAR_MEDIUM, StrId::STR_PROGRESS_BAR_THICK};

constexpr int TITLE_ITEMS = 3;
const StrId titleNames[TITLE_ITEMS] = {StrId::STR_BOOK, StrId::STR_CHAPTER, StrId::STR_HIDE};

constexpr int XTC_STATUS_BAR_ITEMS = 3;
const StrId xtcStatusBarNames[XTC_STATUS_BAR_ITEMS] = {StrId::STR_HIDE, StrId::STR_BOTTOM, StrId::STR_TOP};

constexpr int STATUS_BAR_CLOCK_ITEMS = CrossPointSettings::STATUS_BAR_CLOCK_MODE_COUNT;
const StrId statusBarClockNames[STATUS_BAR_CLOCK_ITEMS] = {StrId::STR_HIDE, StrId::STR_DIR_RIGHT, StrId::STR_DIR_LEFT};

using Field = uint8_t CrossPointSettings::*;
constexpr Field fields[] = {&CrossPointSettings::statusBarChapterPageCount,
                            &CrossPointSettings::statusBarBookProgressPercentage,
                            &CrossPointSettings::statusBarProgressBar,
                            &CrossPointSettings::statusBarProgressBarThickness,
                            &CrossPointSettings::statusBarTitle,
                            &CrossPointSettings::statusBarBattery,
                            &CrossPointSettings::xtcStatusBarMode,
                            &CrossPointSettings::statusBarClock};
constexpr const StrId* choices[] = {nullptr,    nullptr, progressBarNames,  progressBarThicknessNames,
                                    titleNames, nullptr, xtcStatusBarNames, statusBarClockNames};
}  // namespace

StatusBarSettingsActivity::StatusBarSettingsActivity(GfxRenderer& renderer, MappedInputManager& mappedInput)
    : SettingsUiActivity("StatusBarSettings", renderer, mappedInput, XP_UI_SETTINGS_STATUS_BAR) {}

void StatusBarSettingsActivity::onEnter() {
  SettingsUiActivity::onEnter();
  if (!hasUiStorage()) return;

  visibleItemCount = halClock.isAvailable() ? FULL_MENU_ITEMS : BASE_MENU_ITEMS;

  // Normalize the clock position even when the RTC row is hidden.
  for (int i = 0; i < FULL_MENU_ITEMS; ++i) {
    if (!choices[i]) continue;
    auto& value = SETTINGS.*fields[i];
    value = xp_ui_settings_menu_edit(XP_UI_SETTINGS_NORMALIZE_STATUS, i, value, nullptr).value;
  }

  // Labels never change (unlike the values, which track live SETTINGS
  // state), so they're set once here rather than every prepareRows() call.
  for (int i = 0; i < visibleItemCount; i++) {
    rowItems_[i].label = I18N.get(menuNames[i]);
    rowItems_[i].actionValue = static_cast<int16_t>(i);
  }
}

bool StatusBarSettingsActivity::handleCustomInput() {
  return optionPopup.handleInput(mappedInput, [this] { requestUpdate(); });
}

void StatusBarSettingsActivity::activateIndex(const int index) {
  if (optionPopup.isActive()) return;
  selectIndex(index);
  // Activation opens a popup/sub-activity or repaints a new value; a lingering
  // flash would gray an unrelated row.

  handleSelection();
  requestUpdate();
}

void StatusBarSettingsActivity::handleSelection() {
  const int item = selectedIndex();
  if (item < 0 || item >= visibleItemCount) return;
  const XpUiSettingsWrite write{&(SETTINGS.*fields[item]), 1, nullptr};
  const auto edit = xp_ui_settings_menu_edit(XP_UI_SETTINGS_STATUS_BAR, item, *write.field, &write);
  if (edit.kind != XP_UI_SETTINGS_POPUP) return;
  optionPopup.show(menuNames[item], choices[item], 3, edit.value, [field = write.field](int choice) {
    const XpUiSettingsWrite selected{field, 1, nullptr};
    xp_ui_settings_menu_edit(XP_UI_SETTINGS_PICK_STATUS, choice, 0, &selected);
  });
}

std::string StatusBarSettingsActivity::rowValueText(const int index) {
  if (index < 0 || index >= FULL_MENU_ITEMS || !choices[index]) return "";
  return I18N.get(choices[index][SETTINGS.*fields[index]]);
}

void StatusBarSettingsActivity::prepareRows() {
  for (int i = 0; i < visibleItemCount; i++) {
    rowValues_[i] = rowValueText(i);
    rowItems_[i].value = rowValues_[i].empty() ? nullptr : rowValues_[i].c_str();
  }
  setCheckboxRow(rowItems_[ITEM_CHAPTER_PAGE_COUNT], SETTINGS.statusBarChapterPageCount);
  setCheckboxRow(rowItems_[ITEM_BOOK_PROGRESS_PERCENTAGE], SETTINGS.statusBarBookProgressPercentage);
  setCheckboxRow(rowItems_[ITEM_BATTERY], SETTINGS.statusBarBattery);
}

void StatusBarSettingsActivity::render(RenderLock&& lock) {
  if (optionPopup.processOver(renderer, mappedInput, this)) return;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    renderStatusPreview();
    return;
  }
#endif
  SettingsUiActivity::render(std::move(lock));
}
MappedInputManager::Labels StatusBarSettingsActivity::footerLabels() const {
  return mappedInput.mapLabels(tr(STR_BACK), tr(STR_TOGGLE), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
}
void StatusBarSettingsActivity::drawPreview() {
  const auto& metrics = UITheme::getInstance().getMetrics();
  std::string title;
  if (SETTINGS.statusBarTitle == CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE) {
    title = tr(STR_EXAMPLE_BOOK);
  } else if (SETTINGS.statusBarTitle == CrossPointSettings::STATUS_BAR_TITLE::CHAPTER_TITLE) {
    title = tr(STR_EXAMPLE_CHAPTER);
  }

  // Anchor the preview as a footer directly above the button hints.
  GUI.drawStatusBar(renderer, 75, 8, 32, title, metrics.buttonHintsHeight, 0, false);

  renderer.drawCenteredText(UI_10_FONT_ID,
                            renderer.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() -
                                metrics.buttonHintsHeight - previewCaptionPadding,
                            tr(STR_PREVIEW));
}
