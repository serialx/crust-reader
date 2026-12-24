#include "EndOfBookOptions.h"

#include <FsHelpers.h>
#include <GfxRenderer.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_epub_session.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "ReaderChromeListActivity.h"
#include "components/ListBandPresentation.h"
#include "components/NavigationList.h"
#include "components/ReaderListPresentation.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "util/NextBookFinder.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
class EndOfBookOptions::Navigation final : public NavigationList {
  std::string book;
  XpUiReaderListState selection;
  const MappedInputManager* input;

 public:
  Navigation(EndOfBookOptions& owner, const ListBandPresentation::Receipt& receipt)
      : NavigationList(KIND, owner.renderer, receipt),
        book(std::move(owner.sourcePath)),
        selection(owner.next),
        input(owner.renderingInput) {}

 private:
  static bool rebuild(NavigationList& kept, DetachedRows& pixels) {
    auto& self = static_cast<Navigation&>(kept);
    auto& renderer = self.renderer;
    auto& book = self.book;
    const auto& selection = self.selection;
    const auto* input = self.input;
    auto end = makeUniqueNoThrow<EndOfBookOptions>(renderer, selection);
    if (!end || !input) return false;
    const auto slash = book.rfind('/');
    const char* current = slash == std::string::npos ? book.c_str() : book.c_str() + slash + 1;
    const char* folder = slash && slash != std::string::npos ? book.c_str() : "/";
    if (slash != std::string::npos) book[slash] = 0;
    std::unique_ptr<char[]> labels[MAX_SUGGESTIONS];
    const int count = NextBookFinder::readNextLabels(folder, current, labels, MAX_SUGGESTIONS);
    if (slash != std::string::npos) book[slash] = '/';
    if (count < 0) return false;
    end->rowCount = count ? count + 1 : 0;
    end->reopenedLabels = labels;
    end->renderingInput = input;
    sampleReaderChromeTheme(renderer, end->theme);
    const auto rows = end->resources();
    const XpUiBuffer commands{end->commands, nullptr, static_cast<uint16_t>(std::size(end->commands)), 0};
    XpUiScene scene{};
    if (xp_ui_reader_list_view(&selection, XP_UI_READER_END, &end->theme, &rows, &commands, &end->next, &scene,
                               &end->published) != XP_UI_READER_VIEW_OK ||
        !end->prependClear(scene))
      return false;
    const XpUiPaint paint{end.get(), nullptr, nullptr,
                          [](void* raw, uint32_t h, uint32_t generation) -> uint8_t {
                            return generation == 1 &&
                                   (h == XP_UI_READER_FOOTER || static_cast<EndOfBookOptions*>(raw)->text(h));
                          },
                          nullptr};
    return self.freeze(scene, paint, freezeResource, pixels);
  }
  static constexpr Kind KIND = kindOf<Navigation>(rebuild);
};

EndOfBookOptions::~EndOfBookOptions() {
  const auto* receipt = reinterpret_cast<const ListBandPresentation::Receipt*>(&theme);
  if (renderer.presentationSource() == &receipt->source)
    NavigationList::handoff(renderer, new (std::nothrow) Navigation(*this, *receipt));
}
#endif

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

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
const char* EndOfBookOptions::text(uint32_t handle) const {
  if (handle == XP_UI_READER_TITLE) return tr(STR_END_OF_BOOK);
  if (handle == XP_UI_READER_SUBTITLE) return tr(STR_EOB_CONTINUE_WITH);
  if (handle > 0 && handle <= rowCount) {
    if (reopenedLabels) return handle == rowCount ? tr(STR_EOB_HOME) : reopenedLabels[handle - 1].get();
    return rowLabels[handle - 1].c_str();
  }
  return nullptr;
}

XpUiReaderRows EndOfBookOptions::resources() {
  return {
      this,
      nullptr,
      nullptr,
      [](void* p, uint32_t handle, int32_t font, uint8_t bold) -> int32_t {
        const auto& self = *static_cast<EndOfBookOptions*>(p);
        const char* value = self.text(handle);
        return value ? self.renderer.getTextWidth(font, value, static_cast<EpdFontFamily::Style>(bold)) : -1;
      },
      nullptr,
      [](void* p, int32_t font) -> int32_t { return static_cast<EndOfBookOptions*>(p)->renderer.getLineHeight(font); },
      rowCount,
      MAX_ROWS,
      1};
}
#endif

void EndOfBookOptions::view(uint8_t phase, XpEpubEndView& frame, const MappedInputManager& input) {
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
      renderingInput = &input;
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
  }
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool EndOfBookOptions::prependClear(XpUiScene& scene) {
  // The reader clears the canvas before this scene. Its existing command array has room for the clear.
  if (scene.command_count >= std::size(commands)) return false;
  const auto count = scene.command_count;
  std::move_backward(commands, commands + count, commands + count + 1);
  commands[0] = {};
  commands[0].kind = XP_UI_CLEAR;
  commands[0].rect = theme.screen;
  commands[0].paint = 1;
  ++scene.command_count;
  return true;
}

bool EndOfBookOptions::freezeResource(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  const auto& self = *static_cast<EndOfBookOptions*>(p);
  if (c.resource == XP_UI_READER_FOOTER)
    return frame.footer(c, clip,
                        self.renderingInput->mapLabels(tr(STR_BACK), tr(STR_OPEN), tr(STR_DIR_UP), tr(STR_DIR_DOWN)));
  return frame.text(c, clip, self.text(c.resource));
}

#endif
