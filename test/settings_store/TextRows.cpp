#include <HalStorage.h>
#include <xp_ui_text_settings.h>

#include <cassert>
#include <cstring>

#include "SaveList.h"

extern "C" {
volatile uint64_t mbedtls_ct_zero = 0;
}
namespace PluginLocations {
bool anyPluginInstalledOnDisk() { return false; }
}  // namespace PluginLocations

namespace {
using store_test::io;
struct {
  Language getLanguage() { return Language::EN; }
} I18N;
struct RenderLock {
  ~RenderLock() { io.emplace_back("unlock"); }
};
struct {
  void ensureLoaded(int) { io.emplace_back("load"); }
} sdFontSystem;

struct TextSettingsActivity {
  XpUiTextState state{};
  struct ModelLock {
    explicit ModelLock(TextSettingsActivity&) {}
  };
  struct {
    std::function<void(int)> confirm;
    int count = 0;
    void show(auto, auto, int n, int, std::function<void(int)> callback) {
      count = n;
      confirm = callback;
    }
  } optionPopup_;
  struct Registry {
    bool findFamily(const std::string& name) { return name == "Sample"; }
  } registry, *registry_ = &registry;
  struct Font {
    std::string name;
    bool isBuiltin;
    uint8_t settingIndex;
  } fonts_[3] = {{"Built-in", true, 0}, {"Sample", false, 1}, {"Missing", false, 2}};
  struct Size {
    uint8_t pointSize;
  };
  std::vector<Size> sizes_ = {{14}, {18}};
  int renderer = 0;
  bool rejected = false;
  bool rustSceneRejected() const { return rejected; }
  void requestUpdate() { io.emplace_back("update"); }
  int rebuildSizeList() { return SETTINGS.fontPointSize == 18; }
  bool applyFamily(int);
  bool applySize(int);
  void activateRow(int);

  explicit TextSettingsActivity(int tab) {
    xp_ui_text_init(&state, tab, SETTINGS.sdFontFamilyName[0] != 0, rebuildSizeList(), 3, 2, 0);
    state.publisher_enabled = 1;
    io.clear();
  }
};

#include "TextRows.inc"

// Compare the complete file with the native serializer for the same live values.
void checkWrite(std::vector<std::string> events, bool popup = false) {
  events.emplace_back("mkdir:/.crosspoint");
  events.emplace_back("writeFile:/.crosspoint/settings.json");
  if (!popup) events.emplace_back("update");
  assert(io == events);
  auto& file = store_test::files[SETTINGS.getFilePath()];
  const auto bytes = file;
  assert(SETTINGS.saveToFile() && file == bytes);
}

void choices(int tab, int row, uint8_t& value, int first, int step, int count) {
  for (int index = 0; index < count; ++index) {
    TextSettingsActivity screen(tab);
    const auto old = value;
    screen.activateRow(row);
    assert(io == std::vector<std::string>{"update"} && value == old);
    assert(screen.optionPopup_.count == count);
    io.clear();
    screen.optionPopup_.confirm(index);
    assert(value == first + step * index);
    checkWrite({}, true);
  }
  const auto old = value;
  {
    TextSettingsActivity cancel(tab);
    cancel.activateRow(row);
    cancel.optionPopup_.confirm = nullptr;
  }
  assert(io == std::vector<std::string>{"update"} && value == old);
}
}  // namespace

int main() {
  choices(2, 0, SETTINGS.lineSpacing, 0, 1, 7);
  choices(2, 1, SETTINGS.wordSpacing, 50, 25, 7);
  choices(2, 2, SETTINGS.characterSpacing, 0, 1, 5);
  choices(2, 4, SETTINGS.paragraphIndentSpaces, 0, 1, 6);
  choices(2, 5, SETTINGS.paragraphAlignment, 0, 1, 5);
  choices(2, 6, SETTINGS.screenMargin, 5, 5, 8);
  choices(3, 4, SETTINGS.publisherFonts, 0, 1, 3);
  for (int field : {3, 7, 8, 9, 10}) {
    for (int i = 0; i < 2; ++i) {
      TextSettingsActivity screen(field == 3 ? 2 : 3);
      const auto old = SETTINGS.*FIELDS[field];
      screen.activateRow(field == 3 ? 3 : field - 7);
      assert(SETTINGS.*FIELDS[field] == !old);
      checkWrite({});
    }
  }

  SETTINGS.fontPointSize = 14;
  TextSettingsActivity family(0);
  family.activateRow(0);
  assert(io.empty());
  family.activateRow(2);
  assert(io == std::vector<std::string>{"unlock"});
  io.clear();
  family.activateRow(1);
  assert(std::string(SETTINGS.sdFontFamilyName) == "Sample" && family.state.family == 1);
  checkWrite({"load", "unlock"});
  TextSettingsActivity size(1);
  size.rejected = true;
  size.activateRow(1);
  assert((io == std::vector<std::string>{"update", "unlock"}) && SETTINGS.fontPointSize == 14);
  io.clear();
  size.rejected = false;
  size.activateRow(1);
  assert(SETTINGS.fontPointSize == 18 && size.state.size == 1);
  checkWrite({"load", "unlock"});
  TextSettingsActivity reopen(0);
  reopen.activateRow(1);
  assert(io.empty());
  reopen.activateRow(0);
  assert(!SETTINGS.sdFontFamilyName[0] && reopen.state.size == 1);
  checkWrite({"load", "unlock"});

  auto& file = store_test::files[SETTINGS.getFilePath()];
  const auto previous = file;
  const auto old = SETTINGS.extraParagraphSpacing;
  store_test::failWrite = true;
  TextSettingsActivity layout(2);
  layout.activateRow(3);
  assert((io == std::vector<std::string>{"mkdir:/.crosspoint", "writeFile:/.crosspoint/settings.json", "update"}));
  assert(file == previous && SETTINGS.extraParagraphSpacing == !old);
  store_test::failWrite = false;
  assert(SETTINGS.loadFromFile() && SETTINGS.extraParagraphSpacing == old);
}
