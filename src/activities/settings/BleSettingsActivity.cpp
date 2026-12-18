#include "BleSettingsActivity.h"

#include <BlePageTurner.h>
#include <GfxRenderer.h>
#include <I18n.h>

#include <cstring>
#include <iterator>

#include "I18nKeys.h"
#include "MappedInputManager.h"
#include "activities/ActivityManager.h"
#include "components/UITheme.h"

namespace {
constexpr StrId MAP_LABELS[] = {StrId::STR_NEXT_PAGE,       StrId::STR_PREV_PAGE,    StrId::STR_BT_NEXT_CHAPTER,
                                StrId::STR_BT_PREV_CHAPTER, StrId::STR_CONFIRM,      StrId::STR_BACK,
                                StrId::STR_READER_MENU,     StrId::STR_SAVE_CLIPPING};

}  // namespace

void BleSettingsActivity::onEnter() {
  SettingsUiActivity::onEnter();
  if (!hasUiStorage()) return;
  radioVisit = activityManager.visit();
  // A saved opt-in brings the radio up here, so scanning and pairing work at once.
  xp_ui_settings_ble_step(&screen, XP_BLE_VISIT, 0);
  refresh();
  requestUpdate();
}

void BleSettingsActivity::loop() {
  const auto visit = activityManager.visit();
  if (radioVisit != visit && hasUiStorage()) {
    radioVisit = visit;
    xp_ui_settings_ble_step(&screen, XP_BLE_VISIT, 0);
  }
  const bool blocked = consumeRejectedInput();
  if (!blocked && screen.model.view == XP_UI_SETTINGS_BLE_VIEW_MAPPING &&
      mappedInput.wasLongPressed(MappedInputManager::Button::Confirm, 700)) {
    clearMapping(selectedIndex());
  }
  if (!blocked) SettingsUiActivity::loop();
  const auto update = xp_ui_settings_ble_step(&screen, XP_BLE_POLL, 0);
  if (update == XP_BLE_REPAINT_THEN_CHECK) {
    refresh();
    requestUpdate();
    if (xp_ui_settings_ble_step(&screen, XP_BLE_CHECK_STATUS, 0) != XP_BLE_REPAINT) return;
  } else if (update != XP_BLE_REPAINT) {
    return;
  }
  refresh();
  requestUpdate();
}

const char* BleSettingsActivity::headerTitle() const {
  static constexpr StrId titles[] = {StrId::STR_BT_PAGE_TURNER, StrId::STR_BT_SCAN, StrId::STR_BT_PAIRED_REMOTES,
                                     StrId::STR_BT_MAP_BUTTONS};
  return I18N.get(titles[titleView < 4 ? titleView : 0]);
}
void BleSettingsActivity::showView(uint8_t target) {
  {
    RenderLock lock(*this);
    if (rustSceneRejected()) {
      requestUpdate();
      return;
    }
    xp_ui_settings_ble_step(&screen, XP_BLE_SHOW, target);
    resetSelection();
  }
  refresh();
  requestUpdate();
}
void BleSettingsActivity::onBackButton() {
  const auto effect = xp_ui_settings_ble_step(&screen, XP_BLE_BACK, 0);
  if (effect == XP_BLE_FINISH) {
    finish();
    return;
  }
  if (effect == XP_BLE_RESET) resetSelection();
  refresh();
  requestUpdate();
}
const char* BleSettingsActivity::learningNote() const {
  static constexpr StrId notes[] = {StrId::STR_BT_CONNECT_REMOTE, StrId::STR_BT_NO_KEY, StrId::STR_BT_KEYS_NOT_SAVED,
                                    StrId::STR_BT_MAPPING_SAVED, StrId::STR_BT_MAPPING_CLEARED};
  return screen.model.note > 0 && screen.model.note <= std::size(notes) ? I18N.get(notes[screen.model.note - 1])
                                                                        : nullptr;
}

void BleSettingsActivity::refresh() {
  RenderLock lock(*this);
  titleView = screen.model.view;
  XpUiBleStatus st{};
  xp_ui_settings_ble_status(&screen, &st);
  switch (st.status) {
    case 0:
      status = tr(STR_STATE_OFF);
      break;
    case 1:
      status = st.failure;
      break;
    case 2:
      status = tr(STR_BT_START_FAILED);
      break;
    case 3:
      status = bleturner::linked().name;
      break;
    case 4:
      status = tr(STR_CONNECTING);
      break;
    case 5:
      status = tr(STR_SCANNING);
      break;
    default:
      status = tr(STR_STATE_ON);
      break;
  }

  // Labels first: the rows point into them.
  const uint8_t found = st.running ? bleturner::foundCount() : 0;
  const uint8_t bonds = st.running ? bleturner::bondCount() : 0;
  labels.clear();
  for (uint8_t i = 0; i < found; ++i) labels.emplace_back(bleturner::found(i).name);
  for (uint8_t i = 0; i < bonds; ++i) {
    const auto peer = bleturner::bond(i);
    labels.emplace_back(peer.name[0] != '\0' ? peer.name : peer.addr);
  }

  rows.clear();
  static constexpr StrId fixed[] = {StrId::STR_BT_PAGE_TURNER, StrId::STR_BT_SCAN,      StrId::STR_BT_PAIRED_REMOTES,
                                    StrId::STR_BT_MAP_BUTTONS, StrId::STR_BT_STOP_SCAN, StrId::STR_SCANNING,
                                    StrId::STR_BT_NO_DEVICES,  StrId::STR_BT_NO_REMOTES};
  uint32_t bindings[8]{};
  XpUiSettingsBleRow spec{};
  for (uint16_t i = 0; xp_ui_settings_ble_row(&screen, found, bonds, i, &spec, bindings); ++i) {
    SettingsUiRow row;
    row.actionValue = spec.code;
    row.enabled = spec.enabled;
    row.toggle = spec.toggle;
    row.toggleChecked = spec.checked;
    if (spec.label < 8)
      row.label = I18N.get(fixed[spec.label]);
    else if (spec.label < 16)
      row.label = I18N.get(MAP_LABELS[spec.label - 8]);
    else
      row.label = labels[spec.label - 16].c_str();
    switch (spec.subtitle) {
      case 1:
        row.subtitle = status.c_str();
        break;
      case 2:
        row.subtitle = tr(STR_BT_CONNECT_REMOTE);
        break;
      case 3:
        row.subtitle = tr(STR_BT_PRESS_REMOTE);
        break;
      case 4:
        row.subtitle = learningNote();
        break;
    }
    if (spec.value == 1)
      row.value = tr(STR_FORGET_BUTTON);
    else if (spec.value == 2) {
      const auto binding = bindings[i];
      if (binding != 0) {
        bleturner::formatCode(mappingValues[i], sizeof(mappingValues[i]), binding);
        if (binding & bleturner::kHoldBit) {
          const size_t used = strlen(mappingValues[i]);
          snprintf(mappingValues[i] + used, sizeof(mappingValues[i]) - used, " %s", tr(STR_BT_HOLD));
        }
        row.value = mappingValues[i];
      } else
        row.value = tr(STR_NOT_SET);
    }
    rows.push_back(row);
  }
  if (selectedIndex() >= static_cast<int>(rows.size())) selectIndex(static_cast<int>(rows.size()) - 1);
}

void BleSettingsActivity::activateIndex(const int index) {
  if (index < 0 || index >= static_cast<int>(rows.size()) || !rows[index].enabled) return;
  selectIndex(index);
  const auto update = xp_ui_settings_ble_step(&screen, XP_BLE_ACTIVATE, rows[index].actionValue);
  if (update >= XP_BLE_OPEN_MENU && update <= XP_BLE_OPEN_MAPPING) {
    showView(update - XP_BLE_OPEN_MENU);
    return;
  }
  refresh();
  requestUpdate();
}

void BleSettingsActivity::onRowLongPress(const int index) {
  if (screen.model.view == XP_UI_SETTINGS_BLE_VIEW_MAPPING) clearMapping(index);
}

void BleSettingsActivity::clearMapping(const int index) {
  if (xp_ui_settings_ble_step(&screen, XP_BLE_CLEAR, index) != XP_BLE_REPAINT) return;
  refresh();
  requestUpdate();
}
