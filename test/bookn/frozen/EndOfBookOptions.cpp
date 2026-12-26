#include "EndOfBookOptions.h"

#include <FsHelpers.h>
#include <GfxRenderer.h>
#include <xp_epub_session.h>

#include "CrossPointSettings.h"
#include "HapticFeedback.h"
#include "util/NextBookFinder.h"

void EndOfBookOptions::loadOnce(const std::string& currentBookPath, std::string_view homeLabel) {
  if (isLoaded.load(std::memory_order_acquire)) return;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath())
    sourcePath = currentBookPath;
  else
#endif
    sourcePath = FsHelpers::extractFolderPath(currentBookPath);
  names = NextBookFinder::findNextBooks(currentBookPath, MAX_SUGGESTIONS);
  for (const auto& name : names) rowLabels[rowCount++] = name.substr(0, name.rfind('.'));
  if (!names.empty()) rowLabels[rowCount++] = homeLabel;
  isLoaded.store(true, std::memory_order_release);
}

bool EndOfBookOptions::menuActive() const { return isLoaded.load(std::memory_order_acquire) && !names.empty(); }

std::string EndOfBookOptions::fullPath(size_t index) const {
  if (index >= names.size()) return {};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    const auto folder = FsHelpers::extractFolderPath(sourcePath);
    return folder == "/" ? "/" + names[index] : folder + "/" + names[index];
  }
#endif
  return sourcePath == "/" ? "/" + names[index] : sourcePath + "/" + names[index];
}

XpUiReaderEndInput EndOfBookOptions::lockInput() {
  bool resident = false;
#if FREEINK_UC8253_RESIDENT_ONLY
  resident = display.usesBandPath();
#endif
  taskENTER_CRITICAL(&mutex);
  return {&state.list, ready ? &published : nullptr,
          suppressed,  lastHeld,
          rowCount,    suppressedContact,
          lastContact, sceneFailed,
          resident,    SETTINGS.longPressButtonBehavior == CrossPointSettings::OFF};
}

void EndOfBookOptions::finishInput(const XpUiReaderEndInput& loan, XpUiReaderEndResult result, std::string& path) {
  suppressed = loan.suppressed;
  suppressedContact = loan.suppressed_contact;
  lastHeld = loan.last_held;
  lastContact = loan.last_contact;
  taskEXIT_CRITICAL(&mutex);
  if (result.feedback) haptic_feedback::touchAction(false);
  if (result.open_row >= 0) path = fullPath(result.open_row);
}

void EndOfBookOptions::view(uint8_t phase, XpEpubEndView& frame) {
  static_assert(std::extent_v<decltype(frame.labels)> == MAX_ROWS);
  static_assert(sizeof(commands) == 16 * sizeof(XpUiCommand));
  switch (phase) {
    case XP_EPUB_END_SNAPSHOT:
      frame = {};
      taskENTER_CRITICAL(&mutex);
      frame.snapshot = state;
      taskEXIT_CRITICAL(&mutex);
      frame.next = &next;
      frame.theme = &theme;
      frame.commands = commands;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      renderer.forgetPresentation(reinterpret_cast<const PresentationSource*>(&theme));
      frame.bands = display.usesBandPath();
#endif
      [[fallthrough]];
    case XP_EPUB_END_ROWS:
      frame.count = rowCount;
      for (uint16_t i = 0; i < rowCount; ++i)
        frame.labels[i] = {reinterpret_cast<const uint8_t*>(rowLabels[i].c_str()), rowLabels[i].size()};
      break;
    case XP_EPUB_END_LOCK_VIEW:
      taskENTER_CRITICAL(&mutex);
      frame.state = &state;
      frame.hits = &published;
      break;
    case XP_EPUB_END_COMMIT:
      ready = true;
      sceneFailed = false;
      taskEXIT_CRITICAL(&mutex);
      break;
    case XP_EPUB_END_REJECT:
      taskENTER_CRITICAL(&mutex);
      ready = false;
      sceneFailed = true;
      suppressed |= lastHeld;
      suppressedContact |= lastContact;
      taskEXIT_CRITICAL(&mutex);
      break;
    case XP_EPUB_END_KEEP:
      frame.next = &next;
      frame.theme = &theme;
      frame.labels[0] = {reinterpret_cast<const uint8_t*>(sourcePath.data()), sourcePath.size()};
      break;
  }
}
