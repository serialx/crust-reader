#include <GfxRenderer.h>
#include <HalMemory.h>
#include <xp_ui_dictionary.h>

#include "ClippingStore.h"
#include "CrossPointSettings.h"
#include "DictionaryPresentation.h"
#include "MappedInputManager.h"
#include "components/OptionPopup.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "util/DictionaryRegistry.h"
#include "util/WordSelectionInput.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
using Input = WordSelectionInput;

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

struct SelectionIo {
  struct Directory {
    DictionaryRegistry::Context context;
    std::string path;
  };
  static_assert(sizeof(Directory) <= 64 * sizeof(uintptr_t) && alignof(Directory) <= alignof(uintptr_t));
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
  void (*forget)(const void*);
  const PresentationSource* (*options)(const void*, const void*);
  void (*forgetOptions)(const void*, OptionPopup*);
#endif
  const char* (*directory)(Directory*, XpDictionaryRegistry*);
  void (*close)(Directory*);
  void (*touch)(XpUiSelectionInput*, bool, bool);
  bool (*popupButtons)(OptionPopup*, uint8_t);
  void (*error)(OptionPopup*, const char*, const char*, bool*);
  bool (*lowMemory)(size_t);
};
extern "C" const SelectionIo XP_CLIP_SELECTION;
const SelectionIo XP_CLIP_SELECTION{
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
    [](const void* storage) { renderer.forgetDirectPresentation(storage); },
    [](const void* source, const void* parent) { return dictionaryOptionSource(source, parent); },
    [](const void* parent, OptionPopup* popup) { forgetDictionaryOptions(parent, *popup); },
#endif
    [](SelectionIo::Directory* slot, XpDictionaryRegistry* out) -> const char* {
      std::construct_at(slot);
      slot->context.resolved = &slot->path;
      *out = DictionaryRegistry::services(slot->context);
      return SETTINGS.dictionaryName;
    },
    [](SelectionIo::Directory* slot) { std::destroy_at(slot); },
    [](XpUiSelectionInput* event, bool ignore, bool dragging) {
      int x = 0, y = 0;
      if (ignore || dragging)
        event->held = mappedInputManager.isScreenTouchHeld(x, y);
      else if (mappedInputManager.wasScreenTapped(x, y))
        event->tap = 1;
      else
        event->pressed = mappedInputManager.wasScreenTouchPressed(x, y);
      event->input.touch_x = x;
      event->input.touch_y = y;
    },
    [](OptionPopup* popup, uint8_t buttons) {
      bool changed = false;
      popup->handleButtons(buttons & Input::INPUT_PREVIOUS, buttons & Input::INPUT_NEXT, buttons & Input::INPUT_CONFIRM,
                           buttons & Input::INPUT_BACK, [&] { changed = true; });
      return changed;
    },
    [](OptionPopup* popup, const char* title, const char* back, bool* confirmed) {
      popup->show(title, &back, 1, 0, [confirmed](int) { *confirmed = true; });
    },
    [](size_t count) {
      const auto heap = HalMemory::getDefaultHeap();
      return heap.largestBlockBytes < CLIPPING_TEXT_MAX + 1 ||
             heap.freeBytes < CLIPPING_TEXT_MAX + 1 + count * sizeof(uint16_t) + 1024;
    },
};
