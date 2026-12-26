#include <HalStorage.h>
#include <xp_ui_text_settings.h>

#include <cassert>
#include <cstring>
#include <utility>

#include "../text_settings/Owner.h"
#include "StoreTestBoard.h"

extern "C" {
volatile uint64_t mbedtls_ct_zero = 0;
}

namespace {
using store_test::io;
#include "TextRows.inc"

extern "C" void update() { io.emplace_back("update"); }
// Rejection after the row was chosen but before the render lock was acquired.
XpTextOwner* rejectWhileWaiting;
extern "C" void lock_acquired() {
  if (rejectWhileWaiting) reject(rejectWhileWaiting, true);
}
extern "C" void unlock() { io.emplace_back("unlock"); }
extern "C" void refresh(uint8_t) { assert(false); }
extern "C" void feedback(uint8_t) { assert(false); }
extern "C" void on_paint() { assert(false); }

struct TextSettingsActivity : TextScreen {
  explicit TextSettingsActivity(int tab) : TextScreen(tab) {
    assert(entered);
    populate(&owner, 3, 0);
    io.clear();
  }
};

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
    assert(optionCount == count);
    io.clear();
    confirm(index);
    assert(value == first + step * index);
    checkWrite({}, true);
  }
  const auto old = value;
  {
    TextSettingsActivity cancel(tab);
    cancel.activateRow(row);
    confirm = nullptr;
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
  for (auto [field, value] : {std::pair{3, &SETTINGS.extraParagraphSpacing},
                              std::pair{7, &SETTINGS.focusReadingEnabled}, std::pair{8, &SETTINGS.hyphenationEnabled},
                              std::pair{9, &SETTINGS.embeddedStyle}, std::pair{10, &SETTINGS.textAntiAliasing}}) {
    for (int i = 0; i < 2; ++i) {
      TextSettingsActivity screen(field == 3 ? 2 : 3);
      const auto old = *value;
      screen.activateRow(field == 3 ? 3 : field - 7);
      assert(*value == !old);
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
  rejectWhileWaiting = &family.owner;
  family.activateRow(1);
  assert((io == std::vector<std::string>{"update", "unlock"}) && !SETTINGS.sdFontFamilyName[0]);
  rejectWhileWaiting = nullptr;
  reject(&family.owner, false);
  io.clear();
  family.activateRow(1);
  assert(std::string(SETTINGS.sdFontFamilyName) == "Sample" && family.state.family == 1);
  checkWrite({"load", "unlock"});
  TextSettingsActivity size(1);
  rejectWhileWaiting = &size.owner;
  size.activateRow(1);
  assert((io == std::vector<std::string>{"update", "unlock"}) && SETTINGS.fontPointSize == 14);
  io.clear();
  rejectWhileWaiting = nullptr;
  reject(&size.owner, false);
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
