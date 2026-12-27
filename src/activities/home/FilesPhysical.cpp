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

const XpFilesPhysical XP_FILES_PHYSICAL{
    [](HalFile* file) { return file->hasReadError(); },
    [](const char* path) { return Storage.rmdir(path); },
    [](OptionPopup* widget) { new (widget) OptionPopup; },
    [](OptionPopup* widget) { std::destroy_at(widget); },
    [](OptionPopup* widget, const char* subject, const char* const* options, int count, int* selected) {
      widget->show("", subject, options, count, 0, [selected](int i) { *selected = i; });
    },
    [] {
      int x = 0, y = 0;
      mappedInputManager.wasSwipe(&x, &y);
      return XpFilesGesture{int16_t(x), int16_t(y), mappedInputManager.hasTouch(), false, false};
    },
    [](const char** labels) {
      const auto mapped = mappedInputManager.mapLabels(labels[0], labels[1], labels[2], labels[3]);
      labels[0] = mapped.btn1;
      labels[1] = mapped.btn2;
      labels[2] = mapped.btn3;
      labels[3] = mapped.btn4;
    },
#if !FREEINK_BAND_ONLY || FREEINK_DEVICE_X3
    {icon_folder_24_bits, icon_file_text_24_bits, icon_image_24_bits, icon_book_24_bits, icon_file_24_bits},
#endif
#if FREEINK_DEVICE_X3
    {icon_folder_32_bits, icon_file_text_32_bits, icon_image_32_bits, icon_book_32_bits, icon_file_32_bits},
#endif
};
