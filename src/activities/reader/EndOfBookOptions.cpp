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

EndOfBookOptions::EndOfBookOptions(GfxRenderer& renderer) : renderer(renderer) { xp_ui_reader_list_init(&state, 0); }

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
class EndOfBookOptions::Navigation final : public NavigationList {
  std::string book;
  XpUiReaderListState selection;
  const MappedInputManager* input;

 public:
  Navigation(EndOfBookOptions& owner, const ListBandPresentation::Receipt& receipt)
      : NavigationList(owner.renderer, receipt),
        book(std::move(owner.sourcePath)),
        selection(owner.next),
        input(owner.renderingInput) {}

 private:
  bool rebuild(DetachedRows& pixels) override {
    auto end = makeUniqueNoThrow<EndOfBookOptions>(renderer);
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
    return freeze(scene, paint, freezeResource, pixels);
  }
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

EndOfBookOptions::Action EndOfBookOptions::xtcInput(const MappedInputManager& input, std::string* openPath,
                                                    HomeButtonAction home) {
  XpUiInput frame{};
  const MappedInputManager::Button buttons[] = {MappedInputManager::Button::Back, MappedInputManager::Button::Confirm,
                                                MappedInputManager::Button::NavNext,
                                                MappedInputManager::Button::NavPrevious};
  for (unsigned i = 0; i < 4; ++i) {
    if (input.wasPressed(buttons[i], home)) frame.pressed |= 1u << i;
    if (input.isPressed(buttons[i])) frame.held |= 1u << i;
    if (input.wasReleased(buttons[i], home)) frame.released |= 1u << i;
  }
  frame.held_ms = input.getHeldTime(home);
  const auto touch = touchSnapshotFrom(input);
  frame.touch_flags = (touch.touchPressed ? XP_UI_TOUCH_PRESSED : 0) | (touch.touchReleased ? XP_UI_TOUCH_RELEASED : 0);
  if (touch.touchHeld) frame.touch_flags |= XP_UI_TOUCH_HELD;
  frame.touch_x = touch.touchX;
  frame.touch_y = touch.touchY;
  auto loan = lockInput();
  const auto result = xp_ui_reader_end_update(&loan, &frame);
  finishInput(loan, result, *openPath);
  return static_cast<Action>(result.action);
}

const char* EndOfBookOptions::text(uint32_t handle) const {
  if (handle == XP_UI_READER_TITLE) return tr(STR_END_OF_BOOK);
  if (handle == XP_UI_READER_SUBTITLE) return tr(STR_EOB_CONTINUE_WITH);
  if (handle > 0 && handle <= rowCount) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (reopenedLabels) return handle == rowCount ? tr(STR_EOB_HOME) : reopenedLabels[handle - 1].get();
#endif
    return rowLabels[handle - 1].c_str();
  }
  return nullptr;
}

XpUiReaderRows EndOfBookOptions::resources() {
  return {
      this,
      [](void* p, uint16_t first, uint16_t count) -> uint8_t {
        return first + count <= static_cast<EndOfBookOptions*>(p)->rowCount;
      },
      [](void* p, uint16_t index, XpUiReaderRow* row) -> uint8_t {
        if (index >= static_cast<EndOfBookOptions*>(p)->rowCount) return false;
        *row = {static_cast<uint32_t>(index) + 1, 0, 0, 0, 0, 0, {0, 0}};
        return true;
      },
      [](void* p, uint32_t handle, int32_t font, uint8_t bold) -> int32_t {
        const auto& self = *static_cast<EndOfBookOptions*>(p);
        const char* value = self.text(handle);
        return value ? self.renderer.getTextWidth(font, value, static_cast<EpdFontFamily::Style>(bold)) : -1;
      },
      // End rows are single-line. Reject wrapped measurements if the view ever requests one.
      [](void*, uint32_t, int32_t, uint8_t, uint8_t, int16_t) -> int32_t { return -1; },
      [](void* p, int32_t font) -> int32_t { return static_cast<EndOfBookOptions*>(p)->renderer.getLineHeight(font); },
      rowCount, MAX_ROWS, 1};
}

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

bool EndOfBookOptions::render(GfxRenderer& renderer, const MappedInputManager& input) {
  XpUiReaderListState snapshot{};
  taskENTER_CRITICAL(&mutex);
  snapshot = state;
  taskEXIT_CRITICAL(&mutex);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  renderer.forgetPresentation(reinterpret_cast<const PresentationSource*>(&theme));
#endif
  sampleReaderChromeTheme(renderer, theme);
  const auto rows = resources();
  const XpUiBuffer buffer{commands, nullptr, 16, 0};
  XpUiScene scene{};
  XpUiReaderHitLayout nextHits{};
  if (xp_ui_reader_list_view(&snapshot, XP_UI_READER_END, &theme, &rows, &buffer, &next, &scene, &nextHits) !=
      XP_UI_READER_VIEW_OK) {
    taskENTER_CRITICAL(&mutex);
    ready = false;
    sceneFailed = true;
    suppressed |= lastHeld;
    suppressedContact |= lastContact;
    taskEXIT_CRITICAL(&mutex);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (display.usesBandPath()) return true;
#endif
    return false;
  }
  renderingInput = &input;
  const XpUiPaint paint{
      this, nullptr, nullptr,
      [](void* p, uint32_t handle, uint32_t generation) -> uint8_t {
        return generation == 1 && (handle == XP_UI_READER_FOOTER || static_cast<EndOfBookOptions*>(p)->text(handle));
      },
      [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
        auto& self = *static_cast<EndOfBookOptions*>(p);
        if (command->resource == XP_UI_READER_FOOTER) {
          const auto labels =
              self.renderingInput->mapLabels(tr(STR_BACK), tr(STR_OPEN), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
          GUI.drawButtonHints(self.renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
        } else
          self.renderer.drawUiText(*command, clip, self.text(command->resource));
      }};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    if (presentBands(scene, paint, nextHits)) return true;
#if FREEINK_UC8253_RESIDENT_ONLY
    publish(false, nextHits);
    return true;
#endif
  }
#endif
  const bool painted = renderer.drawUiScene(scene, &paint);
  publish(painted, nextHits);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!painted && display.usesBandPath()) return true;
#endif
  return false;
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

bool EndOfBookOptions::presentBands(XpUiScene scene, XpUiPaint paint, const XpUiReaderHitLayout& hits) {
  const auto count = scene.command_count;
  if (!prependClear(scene)) return false;
  XpReaderListResources args{};
  args.kind = XP_UI_READER_END;
  args.storage = &theme;
  args.text = [](void* owner, uint32_t h) { return static_cast<const EndOfBookOptions*>(owner)->text(h); };
  args.labels = {this, nullptr, [](const void* owner, const void*, uint32_t h, uint8_t) {
                   return static_cast<const EndOfBookOptions*>(owner)->text(h);
                 }};
  ListBandPresentation frame(renderer, scene);
  recordReaderList(frame, scene, args);
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (!frame.prepare(paint, freezeResource, true) || !frame.install()) {
    std::move(commands + 1, commands + count + 1, commands);
    return false;
  }
  publish(true, hits);
  renderer.displayBuffer();
  frame.publishRecord();
  LOG_INF("FBF", "End of book bands=%u", frame.bands());
  return true;
}
#endif

void EndOfBookOptions::publish(bool valid, const XpUiReaderHitLayout& nextHits) {
  taskENTER_CRITICAL(&mutex);
  ready = valid;
  sceneFailed = !valid;
  if (!valid) {
    suppressed |= lastHeld;
    suppressedContact |= lastContact;
  }
  if (valid) {
    xp_ui_reader_list_publish(&state, &next, 0);
    published = nextHits;
  }
  taskEXIT_CRITICAL(&mutex);
}
