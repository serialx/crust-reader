#include <FsHelpers.h>
#include <HalStorage.h>
#include <xp_files_physical.h>

#include "CrossPointSettings.h"
#include "activities/ActivityResult.h"
#include "components/OptionPopup.h"
#include "fontIds.h"
#include "util/BookCacheUtils.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

static_assert(sizeof(OptionPopup) <= 180 * sizeof(uintptr_t) && alignof(OptionPopup) <= alignof(uintptr_t));
static_assert(sizeof(HalFile) <= 4 * sizeof(uintptr_t) && alignof(HalFile) <= alignof(uintptr_t));

const XpFilesPhysical XP_FILES_PHYSICAL{
    [](HalFile* out, const char* path, HalFile* parent) {
      // The caller keeps the slot at a fixed address until close.
      new (out) HalFile(parent ? parent->openNextFile() : Storage.open(path));
      if (*out) return true;
      std::destroy_at(out);
      return false;
    },
    [](HalFile* file) { std::destroy_at(file); },
    [](HalFile* file) { return file->isDirectory(); },
    [](HalFile* file) { file->rewindDirectory(); },
    [](HalFile* file) { return file->position(); },
    [](HalFile* file) { return file->hasReadError(); },
    [](HalFile* file, size_t cursor) { return file->seekSet(cursor); },
    [](HalFile* file, char* name, size_t size) { return file->getName(name, size); },
    [](const char** names, size_t n) { std::sort(names, names + n, FsHelpers::directoryEntryLess); },
    [] { return bool(SETTINGS.showHiddenFiles); },
    [](const char* path) { return Storage.rmdir(path); },
    sleepImageChanged,
    [](OptionPopup* widget) { new (widget) OptionPopup; },
    [](OptionPopup* widget) { std::destroy_at(widget); },
    [](OptionPopup* widget, const char* subject, const char* const* options, int count, int* selected) {
      widget->show("", subject, options, count, 0, [selected](int i) { *selected = i; });
    },
    [](bool books, bool ready, uint8_t home) {
      int x = 0, y = 0;
      mappedInputManager.wasSwipe(&x, &y);
      const bool held = books && mappedInputManager.wasLongPressed(MappedInputManager::Button::Confirm, 1000,
                                                                   static_cast<HomeButtonAction>(home));
      const bool contact = ready && mappedInputManager.wasScreenLongPress(x, y);
      return XpFilesGesture{int16_t(x), int16_t(y), mappedInputManager.hasTouch(), held, contact};
    },
    [](XpUiFileLayout* layout, bool* icons, bool* extensions) {
      const auto area = UITheme::getContentArea(renderer);
      layout->theme.safe = {int16_t(area.x), int16_t(area.y), int16_t(area.width), int16_t(area.height)};
      layout->theme.help_font = SMALL_FONT_ID;
      const auto& metrics = UITheme::getInstance().getMetrics();
      layout->hints_height = metrics.buttonHintsHeight;
      layout->side_padding = metrics.contentSidePadding;
      *icons = GUI.showsFileIcons();
      *extensions = SETTINGS.showFileExtensions;
    },
    [](const char** labels) {
      const auto mapped = mappedInputManager.mapLabels(labels[0], labels[1], labels[2], labels[3]);
      labels[0] = mapped.btn1;
      labels[1] = mapped.btn2;
      labels[2] = mapped.btn3;
      labels[3] = mapped.btn4;
    },
    [](const char* name, int16_t* width) {
      const auto icon = UITheme::getFileIcon(name);
      // getFileIcon selects one of the five 24px list assets. Avoid
      // constructing a BitmapRef for the other list icon families here.
      static_assert(UIIcon::Folder == 1 && UIIcon::Text == 2 && UIIcon::Image == 3 && UIIcon::Book == 4 &&
                    UIIcon::File == 5);
      static const freeink::Icon* const files[]{&icon_folder_24, &icon_file_text_24, &icon_image_24, &icon_book_24,
                                                &icon_file_24};
      if (width) *width = icon >= UIIcon::Folder && icon <= UIIcon::File ? files[icon - UIIcon::Folder]->w : 0;
      return static_cast<uint8_t>(icon);
    },
#if !FREEINK_BAND_ONLY
    {icon_folder_24_bits, icon_file_text_24_bits, icon_image_24_bits, icon_book_24_bits, icon_file_24_bits},
#endif
    [](const XpAppLegacy* legacy, void* parent, XpAppText path, bool cancelled) {
      ActivityResult result;
      result.isCancelled = cancelled;
      if (!cancelled)
        result.data.emplace<FilePathResult>().path.assign(reinterpret_cast<const char*>(path.data), path.len);
      legacy->deliver_result(parent, &result);
    }};
