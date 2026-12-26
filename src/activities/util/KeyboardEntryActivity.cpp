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
#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

KeyboardHardware::~KeyboardHardware() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  static_assert(offsetof(KeyboardHardware, history) == 0 && sizeof(History) == 52);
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
  out.centered = m.keyboardCenteredText;
  out.touch = mappedInputManager.hasTouch();
  out.x3 = gpio.deviceIsX3();
  out.language = static_cast<uint8_t>(I18N.getLanguage());
  return out;
}

const XpKeyboardAssets XP_KEYBOARD_ASSETS{
    UI_12_FONT_ID, SMALL_FONT_ID, [] { return fui::lucideArrowBigUpIcon24().data; },
    [] { return fui::lucideDeleteIcon28().data; }, [] { return fui::lucideGlobeIcon24().data; }};

#if !FREEINK_BAND_ONLY || XP_FBF_COMPARE || defined(XP_APP_TEST)
void KeyboardEntryActivity::paintChrome(GfxRenderer& renderer, const MappedInputManager& mappedInput,
                                        const XpUiCommand& command, XpUiRect clip, XpAppText, const XpAppText* hints) {
  switch (command.resource) {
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
#endif

void* xp_keyboard_launch() {
  auto hardware = makeUniqueNoThrow<KeyboardHardware>();
  return hardware && hardware->ready() ? hardware.release() : nullptr;
}
void xp_keyboard_release_launch(void* hardware) { delete static_cast<KeyboardHardware*>(hardware); }
XpUiKeyboardLayouts xp_keyboard_layouts() { return KeyboardEntryActivity::layouts(); }
extern "C" bool xp_keyboard_rounded() { return SETTINGS.uiTheme == CrossPointSettings::ROUNDEDRAFF; }
void xp_keyboard_snapshot(void*, XpUiKeyboardViewLayout* layout, uint16_t* configured, uint8_t* language) {
  if (layout) *layout = KeyboardEntryActivity::viewLayout();
  if (configured) *configured = SETTINGS.keyboardLayouts;
  if (language) *language = static_cast<uint8_t>(I18N.getLanguage());
}
void xp_keyboard_text_lock(void* activity, uint8_t acquire) {
  static_cast<KeyboardHardware*>(activity)->textLock(acquire != 0);
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_FBF_COMPARE
extern "C" int16_t xp_keyboard_sides(uint8_t* theme, bool* edge) {
  if (gpio.hasTouch()) return 0;
  *theme = GUI.homeThemeKind();
  *edge = gpio.hasEdgeSideButtons();
  return renderer.getScreenWidth();
}
#endif
#if !FREEINK_BAND_ONLY || XP_FBF_COMPARE || defined(XP_APP_TEST)
void xp_keyboard_chrome(void*, const XpUiCommand* command, XpUiRect clip, XpAppText title, const XpAppText* labels) {
  KeyboardEntryActivity::paintChrome(renderer, mappedInputManager, *command, clip, title, labels);
}
#endif
