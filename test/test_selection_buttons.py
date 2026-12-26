"""Run with python3 test/test_selection_buttons.py (requires a host C++ compiler)."""

from pathlib import Path
import subprocess
import tempfile
from rust_host import rust_link_flags

ROOT = Path(__file__).resolve().parents[1]
import sys
sys.path.insert(0, str(ROOT / 'test/reader_children'))
from oracle_sources import native_text as reader_text
source = reader_text('src/activities/reader/ClipSelectionActivity.cpp')
header = reader_text('src/activities/reader/ClipSelectionActivity.h')
# Compile the archived poller with a controllable render lock and button clock.
shared = (ROOT / "src/util/WordSelectionInput.h").read_text()
helpers = "class WordSelectionInput" + shared.split("class WordSelectionInput", 1)[1] + "\nusing Input = WordSelectionInput;\n"
method = "void ClipSelectionActivity::loopButtons()" + source.split(
    "void ClipSelectionActivity::loopButtons()", 1
)[1].split("void ClipSelectionActivity::drainRejectedTouch()", 1)[0]
members = "XpUiSelectionState state{};\n"
harness = r"""
#include <algorithm>
#include <array>
#include <cassert>
#include <cstddef>
#include <cstdint>
#include "selection_legacy_wire.h"
uint32_t clockMs = 0;
uint32_t millis() { return clockMs; }
int overflows = 0;
#define LOG_ERR(...) (++overflows)
struct RenderLock {
  enum class Mode { Try };
  static inline bool busy = true;
  explicit RenderLock(Mode) {}
  bool ownsLock() const { return !busy; }
};
struct MappedInputManager {
  enum class Button { ScreenLeft, ScreenRight, ScreenUp, ScreenDown, Confirm, Back, NavPrevious, NavNext };
  uint8_t pressed = 0, released = 0, held = 0;
  bool wasPressed(Button b) const { return pressed & (1 << static_cast<int>(b)); }
  bool wasReleased(Button b) const { return released & (1 << static_cast<int>(b)); }
  bool isPressed(Button b) const { return held & (1 << static_cast<int>(b)); }
};
struct ModelLock { template<typename T> explicit ModelLock(T&) {} };
XpUiInput dictionaryUiInput(const MappedInputManager& input) {
  XpUiInput result{}; result.now_ms = clockMs;
  constexpr unsigned bits[] = {XP_UI_SCREEN_LEFT, XP_UI_SCREEN_RIGHT, XP_UI_SCREEN_UP, XP_UI_SCREEN_DOWN,
                               XP_UI_CONFIRM, XP_UI_BACK, XP_UI_NAV_PREVIOUS, XP_UI_NAV_NEXT};
  for (int i = 0; i < 8; ++i) {
    if (input.pressed & (1 << i)) result.pressed |= bits[i];
    if (input.released & (1 << i)) result.released |= bits[i];
    if (input.held & (1 << i)) result.held |= bits[i];
  }
  return result;
}
""" + helpers + r"""
struct ClipSelectionActivity {
  bool rustSceneRejected() const { return false; }
  bool consumeRejectedInput() { return false; }
  MappedInputManager mappedInput;
  int selected = 5, confirmed = -1;
  bool handleButtons(uint8_t buttons) {
    if (buttons & Input::INPUT_CONFIRM) { confirmed = selected; return true; }
    selected += bool(buttons & Input::INPUT_RIGHT) - bool(buttons & Input::INPUT_LEFT);
    return false;
  }
  void loopButtons();
""" + members + "};\n" + method + r"""
int main() {
  ClipSelectionActivity activity;
  auto poll = [&](uint32_t time, uint8_t pressed, uint8_t held, uint8_t released = 0) {
    clockMs = time;
    activity.mappedInput = {pressed, released, held};
    activity.loopButtons();
  };
  // Two quick taps and Confirm arrive while refresh owns the lock.
  poll(0, Input::INPUT_RIGHT, Input::INPUT_RIGHT);
  poll(40, 0, 0);
  poll(90, Input::INPUT_RIGHT, Input::INPUT_RIGHT);
  poll(130, 0, 0);
  poll(180, 0, 0, Input::INPUT_CONFIRM);
  poll(220, Input::INPUT_LEFT, Input::INPUT_LEFT);
  poll(250, 0, 0);
  assert(activity.selected == 5 && activity.state.pending_count == 4);
  RenderLock::busy = false;
  poll(700, 0, 0);
  assert(activity.selected == 7 && activity.confirmed == 7);
  assert(activity.state.pending_count == 1);
  poll(710, 0, 0);
  assert(activity.selected == 6 && activity.state.pending_count == 0);
  // Hold repeats are captured during refresh, then stop upon release.
  RenderLock::busy = true;
  poll(1000, Input::INPUT_RIGHT, Input::INPUT_RIGHT);
  poll(1499, 0, Input::INPUT_RIGHT);
  assert(activity.state.pending_count == 1);
  poll(1500, 0, Input::INPUT_RIGHT);
  poll(2000, 0, Input::INPUT_RIGHT);
  poll(2010, 0, 0);
  RenderLock::busy = false;
  poll(3000, 0, 0);
  assert(activity.selected == 9 && activity.state.pending_count == 0);
  // A new press resets the repeat delay; unsigned elapsed time survives wrap.
  poll(UINT32_MAX - 100, Input::INPUT_LEFT, Input::INPUT_LEFT);
  poll(398, 0, Input::INPUT_LEFT);
  assert(activity.selected == 8);
  poll(399, 0, Input::INPUT_LEFT);
  assert(activity.selected == 7);
  poll(410, 0, 0);
  // Overflow preserves the queued prefix and reports failure instead of overwriting it.
  RenderLock::busy = true;
  for (int i = 0; i < 17; ++i) poll(500 + i, Input::INPUT_RIGHT, 0);
  assert(activity.state.pending_count == 16 && overflows == 1);
  RenderLock::busy = false;
  poll(600, 0, 0);
  assert(activity.selected == 23 && activity.state.pending_count == 0);
}
"""
# Exercise the empty selector's production popup path, including dismissal without a callback.
loop_prefix = "void ClipSelectionActivity::loop() {" + source.split(
    "void ClipSelectionActivity::loop() {", 1
)[1].split("  XpUiSelectionInput input{};", 1)[0] + "}\n"
popup_source = (ROOT / "src/components/OptionPopup.h").read_text()
popup_buttons = "  bool handleButtons(" + popup_source.split("  bool handleButtons(", 1)[1].split(
    "#if FREEINK_DRIVER_UC8253_X3", 1
)[0]
popup_buttons += "  void confirmSelection(" + popup_source.split("  void confirmSelection(", 1)[1].split("  void activate(", 1)[0]
popup_harness = r"""
#include <xp_option_input.h>
#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstddef>
#include <functional>
#include <vector>
struct RenderLock { ~RenderLock() {} };
struct ModelLock { template<typename T> explicit ModelLock(T&) {} };
struct Input { bool touch = false, back = false, confirm = false, outsideTap = false;
  bool hasTouch() const { return touch; }
  bool isScreenTouchHeld(int&, int&) const { return false; }
};
struct Popup {
  int pendingScroll = 0;
  bool followSelection = false;
  std::atomic<bool> active{true};
  std::atomic<int> selectedIndex{0};
  std::vector<int> ownedStrings{0};
  std::function<void(int)> onSelectCallback;
  bool isActive() const { return active; }
""" + popup_buttons + r"""
  // Model an outside release after the shared touch router finds no dialog hit.
  bool handleInput(const Input& input, const std::function<void()>& update) {
    if (active && input.outsideTap) { active = false; update(); return true; }
    return handleButtons(false, false, input.confirm, input.back, update);
  }
};
struct ClipSelectionActivity {
  bool consumeRejectedInput() { return false; }
  bool rustSceneRejected() const { return false; }
  struct { int ignore_touch=0; } state;
  size_t wordCount = 0;  // extractWords() could not allocate its array.
  Popup actionPopup;
  Input mappedInput;
  int cancellations = 0;
  void requestUpdate() {}
  void cancel() { ++cancellations; }
  void loopButtons() {
    actionPopup.handleButtons(false, false, mappedInput.confirm, mappedInput.back, [this] { requestUpdate(); });
  }
  void drainRejectedTouch();
  void loop();
};
""" + "void ClipSelectionActivity::drainRejectedTouch()" + source.split("void ClipSelectionActivity::drainRejectedTouch()", 1)[1].split("void ClipSelectionActivity::loop()", 1)[0] + loop_prefix + r"""
int main() {
  for (const bool touch : {false, true}) {
    ClipSelectionActivity selection;
    selection.actionPopup.onSelectCallback = [&](int) { selection.cancel(); };
    selection.mappedInput.touch = touch;
    selection.loop();
    assert(selection.actionPopup.isActive() && selection.cancellations == 0);
    selection.mappedInput.back = !touch;
    selection.mappedInput.outsideTap = touch;
    selection.loop();
    assert(!selection.actionPopup.isActive() && selection.cancellations == 0);
    selection.mappedInput.back = selection.mappedInput.outsideTap = false;
    selection.loop();
    assert(selection.cancellations == 1);
  }
  ClipSelectionActivity confirmed;
  confirmed.actionPopup.onSelectCallback = [&](int) { confirmed.cancel(); };
  confirmed.mappedInput.confirm = true;
  confirmed.loop();
  assert(confirmed.cancellations == 1);
  Popup longPopup;
  longPopup.ownedStrings.resize(129);
  int chosen = -1;
  longPopup.onSelectCallback = [&](int index) { chosen = index; };
  longPopup.handleButtons(true, false, false, false, [] {});
  assert(longPopup.selectedIndex == 128);
  longPopup.handleButtons(false, true, false, false, [] {});
  assert(longPopup.selectedIndex == 0);
  for (int i = 0; i < 20; ++i) longPopup.handleButtons(false, true, false, false, [] {});
  longPopup.handleButtons(false, false, true, false, [] {});
  assert(chosen == 20);

  ClipSelectionActivity usable;
  usable.wordCount = 1;
  usable.mappedInput.back = true;
  usable.loop();
  usable.mappedInput.back = false;
  usable.loop();
  assert(usable.cancellations == 0);
}
"""
with tempfile.TemporaryDirectory() as directory:
    cpp = Path(directory) / "selection.cpp"
    executable = Path(directory) / "selection"
    cpp.write_text(harness)
    subprocess.run(["c++", "-std=c++20", str(cpp), "-I", str(ROOT / "test/reader_children"), *rust_link_flags(), "-o", str(executable)], check=True)
    subprocess.run([str(executable)], check=True)
    cpp.write_text(popup_harness)
    subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", str(cpp), "-I", str(ROOT / "test/reader_children"), *rust_link_flags(), "-o", str(executable)], check=True)
    subprocess.run([str(executable)], check=True)
print("Selection button and popup regression checks passed")
