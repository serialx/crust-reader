#include <xp_option_input.h>
#include <xp_ui_home.h>

#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstdio>
#include <functional>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

constexpr int GO_HOME_MS = 1000;
enum class StrId { STR_OPEN, STR_DELETE, STR_RENAME, STR_FILENAME, STR_DELETE_ITEM_CONFIRM };
struct {
  const char* get(StrId) { return "option"; }
} I18N;
struct MappedInputManager {
  enum class Button { Confirm };
  uint16_t pressed = 0, released = 0;
  bool longPress = false, longTouch = false, touch = false;
  bool hasTouch() const { return touch; }
  bool wasLongPressed(Button, int) { return longPress; }
  bool wasScreenLongPress(int& x, int& y) {
    x = y = 5;
    return longTouch;
  }
  void wasSwipe(int* x, int* y) { *x = *y = 5; }
};
class OptionPopup {
 public:
  int pendingScroll = 0;
  bool followSelection = false;
  int firstOption = 0, visibleOptions = 1;
  std::atomic<bool> active{false}, uiReady{false};
  std::string title, headline, message;
  std::vector<std::string> ownedStrings;
  std::atomic<int> selectedIndex{0};
  std::function<void(int)> onSelectCallback;
  bool isActive() const { return active; }
  bool handleInput(MappedInputManager& i, const std::function<void()>& redraw) {
    return handleButtons(false, false, i.released & XP_UI_CONFIRM, i.released & XP_UI_BACK, redraw);
  }
  // POPUP_METHODS
};
class RustActivityAdapter {
 public:
  MappedInputManager mappedInput;
  struct ModelLock {
    explicit ModelLock(RustActivityAdapter&) {}
  };
  virtual XpUiEffect updateRust(const XpUiInput&) = 0;
  virtual XpUiInterest rustInterest(uint32_t) const = 0;
  virtual void applyRustEffect(const XpUiEffect&) = 0;
  bool consumeRejectedInput() { return false; }
  void loop() {
    XpUiInput i{};
    i.pressed = mappedInput.pressed;
    i.released = mappedInput.released;
    i.now_ms = 2000;
    if (xp_ui_input_due(&rustInterestValue(), &i)) applyRustEffect(updateRust(i));
  }
  XpUiInterest interest{};
  const XpUiInterest& rustInterestValue() {
    interest = rustInterest(2000);
    return interest;
  }
  void requestUpdate() {}
};
// FILE_ACTIONS
#define tr(id) I18N.get(StrId::id)
struct RenderLock {
  static inline bool held = false;
  explicit RenderLock(RustActivityAdapter&) {
    assert(!held);
    held = true;
  }
  void unlock() { held = false; }
  ~RenderLock() { unlock(); }
};
class FileBrowserActivity : public RustActivityAdapter {
 public:
  enum class Mode { Books, Firmware };
  Mode mode = Mode::Books;
  XpUiFileState state{};
  XpUiHomeListHits publishedHits{};
  struct {
    bool ready = true;
  } publication;
  bool nativeLongPress = false, nativeLongTouch = false;
  int nativeTouchX = 0, nativeTouchY = 0;
  uint8_t touchFeedback = 0;
  std::string basepath = "/";
  std::vector<std::string> files{"first.epub", "second.epub", "folder/"};
  OptionPopup optionPopup;
  std::unique_ptr<char[]> fileNameBuffer = std::make_unique<char[]>(NAME_BUFFER_SIZE);
  std::vector<XpUiEffect> effects;
  FileBrowserActivity() {
    xp_ui_file_init(&state, 0);
    state.list.selected = 1;
  }
  int listCount() const { return files.size(); }
  std::string_view entryName(size_t index) const { return files[index]; }
  XpUiFileFacts facts(int selected) const;
  void activateSelected();
  void showEntryActions();
  void loop();
  XpUiInterest rustInterest(uint32_t) const override;
  XpUiEffect updateRust(const XpUiInput&) override;
  void deleteSelected();
  void startRename();
  void renameSelectedFile(const std::string&, const std::string&, const std::string&, const std::string&);
  bool removeDirFile(const std::string&);
  void loaded(uint8_t reason, int selected = 0);
  size_t findEntry(const std::string&) const;
  int renderer = 0;
  size_t fileCount = files.size();
  ActivityResultHandler deliver;
  std::string subject;
  size_t maximum = 0;
  void startActivityForResult(std::unique_ptr<KeyboardEntryActivity> keyboard, ActivityResultHandler handler) {
    subject = keyboard->stem;
    maximum = keyboard->maximum;
    deliver = std::move(handler);
  }
  void startActivityForResult(std::unique_ptr<ConfirmationActivity> dialog, ActivityResultHandler handler) {
    subject = dialog->subject;
    deliver = std::move(handler);
  }
  void loadFiles() {
    assert(RenderLock::held);
    Storage.record("reload");
    files.clear();
    for (const auto& path : Storage.paths)
      if (path.ends_with(".epub")) files.push_back(path.substr(path.rfind('/') + 1));
    fileCount = files.size();
  }
  using RustActivityAdapter::requestUpdate;
  void requestUpdate(bool immediate) {
    assert(immediate && !RenderLock::held);
    Storage.record("refresh");
  }
  void applyRustEffect(const XpUiEffect& effect) override {
    if (effect.kind == XP_UI_FILE_OPTIONS) showEntryActions();
    if (effect.kind) effects.push_back(effect);
  }
};
