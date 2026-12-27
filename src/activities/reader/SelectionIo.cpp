#include <GfxRenderer.h>
#include <xp_ui_dictionary.h>

#include "MappedInputManager.h"
#include "components/OptionPopup.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "util/DictionaryRegistry.h"
#include "util/WordSelectionInput.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
using Input = WordSelectionInput;

struct ReaderInsets {
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads Insets in selection and manual.
  int16_t top, right, bottom, left;
};
extern "C" ReaderInsets xp_reader_insets() {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  return {int16_t(top), int16_t(right), int16_t(bottom), int16_t(left)};
}

#ifdef XP_APP_TEST
XpUiSelectionLayout selectionLayoutFacts(const GfxRenderer& renderer, const MappedInputManager& mappedInput) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const int font = uiScaleSpec().smallFontId;
  return {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
           static_cast<int16_t>(safe.height)},
          static_cast<int16_t>(top),
          static_cast<int16_t>(right),
          static_cast<int16_t>(bottom),
          static_cast<int16_t>(left),
          static_cast<int16_t>(m.verticalSpacing),
          static_cast<int16_t>(m.menuSpacing),
          static_cast<int16_t>(m.topPadding),
          0,
          0,
          0,
          font,
          static_cast<uint8_t>(mappedInput.hasTouch()),
          static_cast<uint8_t>(m.controlRadius),
          0,
          0};
}

#endif
namespace {
struct Directory {
  DictionaryRegistry::Context context;
  std::string path;
};
static_assert(sizeof(Directory) <= 64 * sizeof(uintptr_t) && alignof(Directory) <= alignof(uintptr_t));
}  // namespace
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
extern "C" void xp_selection_forget(const void* storage) { renderer.forgetDirectPresentation(storage); }
#endif
extern "C" void xp_selection_directory(Directory* slot, XpDictionaryRegistry* out) {
  std::construct_at(slot);
  slot->context.resolved = &slot->path;
  *out = DictionaryRegistry::services(slot->context);
}
extern "C" void xp_selection_close(Directory* slot) { std::destroy_at(slot); }
extern "C" bool xp_selection_held(int* x, int* y) { return mappedInputManager.isScreenTouchHeld(*x, *y); }
extern "C" bool xp_selection_tapped(int* x, int* y) { return mappedInputManager.wasScreenTapped(*x, *y); }
extern "C" bool xp_selection_pressed(int* x, int* y) { return mappedInputManager.wasScreenTouchPressed(*x, *y); }
extern "C" bool xp_selection_buttons(OptionPopup* popup, uint8_t buttons) {
  bool changed = false;
  popup->handleButtons(buttons & Input::INPUT_PREVIOUS, buttons & Input::INPUT_NEXT, buttons & Input::INPUT_CONFIRM,
                       buttons & Input::INPUT_BACK, [&] { changed = true; });
  return changed;
}
extern "C" void xp_selection_error(OptionPopup* popup, const char* title, const char* back, bool* confirmed) {
  popup->show(title, &back, 1, 0, [confirmed](int) { *confirmed = true; });
}
