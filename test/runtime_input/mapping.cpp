#include <xp_app.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cassert>
#include <cstdio>

#include "ButtonNavigator.h"
#include "MappedInputManager.h"

using B = MappedInputManager::Button;
using H = HomeButtonAction;
using S = MappedInputManager::SwipeDir;
uint64_t trace = 1;
void note(uint32_t v) { trace = trace * 0x100000001b3ULL ^ v; }
void checkpoint() { std::printf("%016llx\n", static_cast<unsigned long long>(trace)); }
uint32_t tick;
unsigned long millis() {
  note(403);
  return tick++;
}
struct GfxRenderer {
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  uint8_t angle{};
  Orientation getOrientation() const { return static_cast<Orientation>(angle); }
} renderer;
struct CrossPointSettings {
  enum { PREV_NEXT, NEXT_PREV, SIDE_BUTTONS_DISABLED, NEXT_NEXT, PREV_PREV };
  enum { VIBRATION_TOUCH_PAGE = 1, IGNORE = 0 };
  enum SHORT_PWRBTN { PWR_CONFIRM = 1 };
  uint8_t frontButtonBack{}, frontButtonConfirm{1}, frontButtonLeft{2}, frontButtonRight{3};
  uint8_t sideButtonLayout{}, frontButtonFollowOrientation{}, sideButtonFollowOrientation{};
  uint8_t vibration{1}, hapticIntensity{3}, shortPwrBtn{1}, doublePwrBtn{};
  static inline bool canDouble;
  static bool hasPowerDoubleClick() { return canDouble; }
} SETTINGS;
namespace BoardConfig {
bool onePage;
bool isOnePage() { return onePage; }
}  // namespace BoardConfig
namespace PowerButtonInput {
constexpr unsigned LONG_PRESS_MS = 500;
}
namespace pageturner {
std::atomic<bool> holdsCpu;
}
namespace HeaderBackTapTarget {
bool contains(int x, int) { return x < 22; }
}  // namespace HeaderBackTapTarget
namespace HalHaptics {
void longPress(bool enabled, int intensity) { note(500 + 10 * enabled + intensity); }
}  // namespace HalHaptics
constexpr unsigned TOUCH_HELD_OVERRIDE_WINDOW_MS = 250;
HalGPIO gpio;
MappedInputManager mappedInputManager(gpio, renderer);
auto& mapped = mappedInputManager;
uint8_t contact;
HomeButtonAction MappedInputManager::homeButtonAction() { return H::Ignore; }
bool MappedInputManager::wasBackGesture() const {
  note(410);
  return gpio.touch && (contact & 1);
}
bool MappedInputManager::wasBottomEdgeUpSwipe() const { return gpio.touch && (contact & 2); }
bool MappedInputManager::wasTopEdgeDownSwipe() const { return gpio.touch && (contact & 4); }
bool MappedInputManager::wasScreenLongPress(int&, int&) const {
  assert(false);
  return false;
}
bool MappedInputManager::isScreenTouchHeld(int& x, int& y) const {
  note(411);
  x = 10;
  y = 70;
  return gpio.touch && (contact & 8);
}
bool MappedInputManager::wasScreenTouchDown(int& x, int& y) const {
  note(412);
  x = 20;
  y = 71;
  return gpio.touch && (contact & 16);
}
bool MappedInputManager::wasScreenTouchReleased() const {
  note(413);
  return gpio.touch && (contact & 32);
}
bool MappedInputManager::wasScreenTapped(int& x, int& y) const {
  note(414);
  x = 21 + (contact & 1);
  y = 43 + ((contact >> 1) & 1);
  return gpio.touch && (contact & 64);
}
S MappedInputManager::wasSwipe(int*, int*) const {
  note(415);
  return gpio.touch ? static_cast<S>(contact % 5) : S::None;
}
namespace freeink::ui {
struct InputSnapshot {
  int16_t touchX, touchY;
  bool touchPressed, touchReleased, touchHeld, longPress;
};
}  // namespace freeink::ui
#include "methods.inc"

void record(const XpUiInput& in) {
  note(in.pressed);
  note(in.released);
  note(in.held);
  note(in.now_ms);
  note(in.held_ms);
  note(in.touch_flags);
  note(in.touch_x);
  note(in.touch_y);
  note(in.swipe);
  note(in.reserved);
  note(in.action);
  note(in.value);
}
void frame(bool physical, bool full, bool consume, H home) {
  XpAppMappedSnapshot f{};
  mappedSnapshot(physical, full, consume, static_cast<uint8_t>(home), &f);
  record(f.input);
  note(f.power_held_ms);
  // Only the adjacent one-byte fields, never tail padding.
  const auto* bytes = reinterpret_cast<const unsigned char*>(&f);
  for (size_t i = offsetof(XpAppMappedSnapshot, power_physical); i <= offsetof(XpAppMappedSnapshot, front_pressed); ++i)
    note(bytes[i]);
  if (full) {
    auto reader = rustInputSnapshot(mapped, home);
    assert(f.input.pressed == reader.pressed && f.input.released == reader.released && f.input.held == reader.held);
    record(reader);
  }
}
int main() {
  std::array<uint8_t, 4> roles{0, 1, 2, 3};
  for (int order = 0; order < 26; ++order) {
    if (order == 24) roles = {2, 2, 255, 6};
    if (order == 25) roles = {0, 1, 2, 3};  // Reset after a broken remap.
    SETTINGS.frontButtonBack = roles[0];
    SETTINGS.frontButtonConfirm = roles[1];
    SETTINGS.frontButtonLeft = roles[2];
    SETTINGS.frontButtonRight = roles[3];
    for (int mode = 0; mode < 64; ++mode) {
      renderer.angle = mode & 3;
      gpio.touch = mode & 4;
      SETTINGS.frontButtonFollowOrientation = (mode >> 3) & 1;
      SETTINGS.sideButtonFollowOrientation = (mode >> 4) & 1;
      BoardConfig::onePage = mode & 32;
      for (auto slot : MappedInputManager::frontButtonsInPhysicalOrder()) note(slot);
      for (int layout = 0; layout < 6; ++layout) {
        SETTINGS.sideButtonLayout = layout;
        for (int b = 0; b < 15; ++b) note(mapped.controlButton(static_cast<B>(b)));
        for (int key = 0; key < 128; ++key) {
          contact = key;
          gpio.press = key;
          gpio.release = (key * 19) & 127;
          gpio.held = (key * 13) & 127;
          gpio.page = key;
          gpio.home = key & 4;
          gpio.physical = key & 8;
          gpio.duration = 499 + key % 3;
          SETTINGS.canDouble = key & 1;
          SETTINGS.doublePwrBtn = key & 2;
          pageturner::holdsCpu = key & 16;
          auto action = key & 32 ? H::Confirm : key & 64 ? H::Home : H::Ignore;
          frame(true, true, false, action);
          if (key % 17 == 0) {
            for (uint32_t bit = 0; bit < 16; ++bit) {
              for (uint8_t kind = 0; kind < 3; ++kind)
                note(reader_probe(1u << bit, kind, static_cast<uint8_t>(action)));
            }
            note(reader_probe(0, 0, 0));
            note(reader_probe(XP_UI_BACK | XP_UI_CONFIRM, 0, 0));
            frame(false, false, false, action);
            frame(false, true, false, action);
            frame(true, false, false, action);
            frame(false, false, true, action);
            frame(false, true, true, action);
          }
        }
        checkpoint();
      }
    }
    std::next_permutation(roles.begin(), roles.end());
  }
  SETTINGS = {};
  gpio = {};
  renderer.angle = 0;
  for (auto click : {RemoteButton::None, RemoteButton::Confirm, RemoteButton::Back, RemoteButton::Next,
                     RemoteButton::Previous, RemoteButton::Home}) {
    mapped.pollRaw();
    gpio.press = 1;
    note(mapped.injectRemoteClick(click));
    gpio.press = 0;
    note(mapped.injectRemoteClick(click));
    note(mapped.injectRemoteClick(RemoteButton::Back));
    frame(false, true, true, H::Ignore);
    mapped.pollRaw();
    frame(false, true, false, H::Ignore);
    checkpoint();
  }
  for (int b = 0; b < 15; ++b) {
    gpio.held = gpio.page = 127;
    gpio.release = 0;
    for (unsigned elapsed : {499, 500, 501}) {
      gpio.duration = elapsed;
      note(mapped.wasLongPressed(static_cast<B>(b), 500, H::Ignore));
    }
    note(mapped.wasLongPressed(B::Confirm, 500, H::Ignore));
    // A popup takes ownership. It sees the current mapping at release, then the resumed owner sees no second edge.
    std::swap(SETTINGS.frontButtonBack, SETTINGS.frontButtonConfirm);
    renderer.angle ^= 2;
    gpio.held = 0;
    mapped.pollFinish();
    for (uint8_t release : {127, 1, 2}) {
      gpio.release = release;
      frame(false, false, true, H::Ignore);
      frame(false, false, true, H::Ignore);
    }
    checkpoint();
  }
  ButtonNavigator::setMappedInputManager(mapped);
  ButtonNavigator navigator;
  gpio = {};
  gpio.held = 127;
  for (uint32_t now : {499u, 500u, 501u, 1001u, 1002u, UINT32_MAX - 20, 480u}) {
    tick = now;
    gpio.duration = std::min(now, 501u);
    navigator.onNextContinuous([] { note(800); });
  }
  checkpoint();
}
