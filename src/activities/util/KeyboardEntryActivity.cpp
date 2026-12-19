#include "KeyboardEntryActivity.h"

#include <BoardConfig.h>
#include <FreeInkUIGfxRenderer.h>
#include <HalGPIO.h>
#include <I18n.h>

#include <algorithm>
#include <cstddef>
#include <cstring>

#include "CrossPointSettings.h"
#include "KeyboardLayoutSet.h"
#include "components/UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

XpAppKeyboardLaunch KeyboardEntryActivity::launch() const {
  return {{reinterpret_cast<const uint8_t*>(title.data()), title.size()},
          {reinterpret_cast<const uint8_t*>(initialText.data()), initialText.size()},
          maxLength,
          static_cast<uint8_t>(inputType)};
}

KeyboardHardware::~KeyboardHardware() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  renderer.forgetPresentation(&history.source);
#endif
  if (textMutex) vSemaphoreDelete(textMutex);
}

namespace fui = freeink::ui;
XpUiKeyboardLayouts KeyboardEntryActivity::layouts() {
  return {
      nullptr,
      [](void*, uint8_t id, uint8_t shift, uint8_t symbols, uint8_t language, uint8_t row) -> XpUiKeyboardRow {
        if (id >= keyboard_layouts::COUNT) return {};
        const auto& layout = fui::builtinKeyboardLayout(keyboard_layouts::ALL[id].id, shift, symbols, true, language);
        if (row >= layout.rowCount) return {};
        const auto& value = layout.rows[row];
        return {value.count, value.insetUnits, static_cast<uint8_t>(value.independentKeyWidth),
                static_cast<uint8_t>(!BoardConfig::hasHorizontalKeys())};
      },
      [](void*, uint8_t id, uint8_t shift, uint8_t symbols, uint8_t language, uint8_t row,
         uint8_t col) -> XpUiKeyboardKey {
        if (id >= keyboard_layouts::COUNT) return {};
        const auto& layout = fui::builtinKeyboardLayout(keyboard_layouts::ALL[id].id, shift, symbols, true, language);
        if (row >= layout.rowCount || col >= layout.rows[row].count) return {};
        const auto& key = layout.rows[row].keys[col];
        return {key.label, key.output, key.alt, key.value, static_cast<uint8_t>(key.kind), key.widthUnits};
      }};
}

XpUiKeyboardViewLayout KeyboardEntryActivity::viewLayout() {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto content = UITheme::getContentArea(renderer);
  XpUiKeyboardViewLayout out{};
  out.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                static_cast<int16_t>(renderer.getScreenHeight())};
  out.content = {static_cast<int16_t>(content.x), static_cast<int16_t>(content.y), static_cast<int16_t>(content.width),
                 static_cast<int16_t>(content.height)};
  out.font = UI_12_FONT_ID;
  out.small_font = SMALL_FONT_ID;
  out.top_padding = m.topPadding;
  out.header_height = m.headerHeight;
  out.spacing = m.verticalSpacing;
  out.vertical_offset = m.keyboardVerticalOffset;
  out.key_spacing = m.keyboardKeySpacing;
  out.key_height = m.keyboardKeyHeight;
  out.hints_height = m.buttonHintsHeight;
  out.side_width = m.sideButtonHintsWidth;
  out.text_percent = m.keyboardTextFieldWidthPercent;
  out.field_normal = m.textFieldNormalThickness;
  out.field_cursor = m.textFieldCursorThickness;
  out.field_end = m.textFieldLineEndOffset;
  if (SETTINGS.uiTheme == CrossPointSettings::ROUNDEDRAFF) {
    out.field_normal = 2;
    out.field_cursor = 3;
    out.field_end = -1;
  }
  out.centered = m.keyboardCenteredText;
  out.touch = mappedInputManager.hasTouch();
  out.x3 = gpio.deviceIsX3();
  out.language = static_cast<uint8_t>(I18N.getLanguage());
  const StrId ids[] = {StrId::STR_OK_BUTTON,
                       StrId::STR_KEY_MODE_ABC,
                       StrId::STR_KEY_MODE_SYMBOLS,
                       StrId::STR_KB_TIPS,
                       StrId::STR_KB_HINT_TOGGLE_HIDE_PASSWORD,
                       StrId::STR_KB_HINT_TOGGLE_SHOW_PASSWORD,
                       StrId::STR_KB_HINT_RETURN_CURSOR,
                       StrId::STR_KB_HINT_MOVE_CURSOR,
                       StrId::STR_KB_HINT_HIDE_PASSWORD,
                       StrId::STR_KB_HINT_SHOW_PASSWORD,
                       StrId::STR_KB_HINT_EDIT_ENTRY,
                       StrId::STR_KB_HINT_RETURN_KEYBOARD,
                       StrId::STR_KB_HINT_EXIT_URL_MODE,
                       StrId::STR_KB_HINT_CLEAR_TEXT,
                       StrId::STR_KB_HINT_SECONDARY_CHAR,
                       StrId::STR_KB_HINT_LOWER_SECONDARY,
                       StrId::STR_KB_HINT_UPPER_SECONDARY,
                       StrId::STR_KB_HINT_URL_SNIPPETS};
  for (unsigned i = 0; i < std::size(ids); ++i) out.strings[i] = static_cast<uint16_t>(ids[i]);
  return out;
}

const XpKeyboardAssets XP_KEYBOARD_ASSETS{
    UI_12_FONT_ID, SMALL_FONT_ID, [] { return fui::lucideArrowBigUpIcon24().data; },
    [] { return fui::lucideDeleteIcon28().data; }, [] { return fui::lucideGlobeIcon24().data; }};

void KeyboardEntryActivity::paintChrome(GfxRenderer& renderer, const MappedInputManager& mappedInput,
                                        const XpUiCommand& command, XpUiRect clip, XpAppText text,
                                        const XpAppText* hints) {
  switch (command.resource) {
    case 1: {
      const auto r = command.rect;
      GUI.drawHeader(renderer, Rect{r.x, r.y, r.w, r.h}, reinterpret_cast<const char*>(text.data));
      break;
    }
    case 2: {
      const auto label = [hints](size_t i) { return reinterpret_cast<const char*>(hints[i].data); };
      const auto labels = mappedInput.mapLabels(label(0), label(1), label(2), label(3));
      GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
      break;
    }
    case 3:
      GUI.drawSideButtonHints(renderer, ">", "<");
      break;
  }
}

void* xp_keyboard_launch() {
  auto hardware = makeUniqueNoThrow<KeyboardHardware>();
  return hardware && hardware->ready() ? hardware.release() : nullptr;
}
void xp_keyboard_release_launch(void* hardware) { delete static_cast<KeyboardHardware*>(hardware); }
XpUiKeyboardLayouts xp_keyboard_layouts() { return KeyboardEntryActivity::layouts(); }
void xp_keyboard_snapshot(void*, XpUiKeyboardViewLayout* layout, uint16_t* configured, uint8_t* language) {
  if (layout) *layout = KeyboardEntryActivity::viewLayout();
  if (configured) *configured = SETTINGS.keyboardLayouts;
  if (language) *language = static_cast<uint8_t>(I18N.getLanguage());
}
void xp_keyboard_text_lock(void* activity, uint8_t acquire) {
  static_cast<KeyboardHardware*>(activity)->textLock(acquire != 0);
}
void xp_keyboard_chrome(void*, const XpUiCommand* command, XpUiRect clip, XpAppText title, const XpAppText* labels) {
  KeyboardEntryActivity::paintChrome(renderer, mappedInputManager, *command, clip, title, labels);
}
void xp_keyboard_deliver(const XpAppLegacy* legacy, void* parent, XpAppText text, uint8_t cancelled) {
  ActivityResult result;
  result.isCancelled = cancelled != 0;
  if (!cancelled) {
    result.data =
        KeyboardResult{text.len ? std::string(reinterpret_cast<const char*>(text.data), text.len) : std::string()};
  }
  legacy->deliver_result(parent, &result);
}
