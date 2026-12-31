#include <HalStorage.h>
#include <xp_files_physical.h>

#include "CrossPointSettings.h"
#include "components/OptionPopup.h"
#include "components/icons/listIcons.h"
#include "fontIds.h"
#include "util/BookCacheUtils.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

static_assert(sizeof(OptionPopup) <= 180 * sizeof(uintptr_t) && alignof(OptionPopup) <= alignof(uintptr_t));
static_assert(sizeof(HalFile) <= 4 * sizeof(uintptr_t) && alignof(HalFile) <= alignof(uintptr_t));

struct FileArea {
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads FileArea in files.
  XpUiRect safe;
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads FileArea in files.
  int16_t hints, side;
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads FileArea in files.
  bool icons, extensions;
};
extern "C" FileArea xp_files_area() {
  const auto area = UITheme::getContentArea(renderer);
  const auto& m = UITheme::getInstance().getMetrics();
  return {{int16_t(area.x), int16_t(area.y), int16_t(area.width), int16_t(area.height)},
          int16_t(m.buttonHintsHeight),
          int16_t(m.contentSidePadding),
          GUI.showsFileIcons(),
          bool(SETTINGS.showFileExtensions)};
}

extern "C" void xp_browser_popup_init(OptionPopup* widget) { new (widget) OptionPopup; }
extern "C" void xp_browser_popup_destroy(OptionPopup* widget) { std::destroy_at(widget); }
extern "C" void xp_browser_popup_show(OptionPopup* widget, const char* subject, const char* const* options, int count,
                                      int* selected) {
  if (!widget || !subject || !options || !selected || count < 2 || count > 3) return;
  widget->show("", subject, options, count, 0, [selected](int i) { *selected = i; });
}

extern "C" XpFilesGesture xp_browser_gesture() {
  int x = 0, y = 0;
  mappedInputManager.wasSwipe(&x, &y);
  return {int16_t(x), int16_t(y), mappedInputManager.hasTouch(), false, false};
}

#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
extern "C" const uint8_t* xp_browser_mask(uint8_t id, uint16_t size) {
  static constexpr const uint8_t* small[] = {icon_folder_24_bits, icon_file_text_24_bits, icon_image_24_bits,
                                             icon_book_24_bits, icon_file_24_bits};
  if (id < 1 || id > 5) return nullptr;
#if FREEINK_DEVICE_X3
  if (size == 32) {
    static constexpr const uint8_t* large[] = {icon_folder_32_bits, icon_file_text_32_bits, icon_image_32_bits,
                                               icon_book_32_bits, icon_file_32_bits};
    return large[id - 1];
  }
#endif
  return size == 24 ? small[id - 1] : nullptr;
}
#endif
