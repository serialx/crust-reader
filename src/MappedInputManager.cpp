#include "MappedInputManager.h"

#include <BoardConfig.h>
#include <FreeInkUICore.h>
#include <GfxRenderer.h>
#include <HalHaptics.h>
#include <xp_app.h>

#include <algorithm>
#include <cstdlib>
#include <cstring>

#include "CrossPointSettings.h"
#include "activities/ActivityManager.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UITheme.h"
#include "util/PowerButtonInput.h"

namespace fui = freeink::ui;

bool MappedInputManager::isPowerHeld() const {
  return gpio.isPressed(HalGPIO::BTN_POWER) || gpio.isPowerButtonPhysicallyPressed();
}

// The loop owns one set of latches, including before App installation.
struct ButtonLatches {
  // cppcheck-suppress unusedStructMember // Rust reads Latches::fired in app/buttons.rs.
  uint16_t fired;
  // cppcheck-suppress unusedStructMember // Rust reads Latches::suppressed in app/buttons.rs.
  uint16_t suppressed;
  uint8_t click;
};
static ButtonLatches latches{};
extern "C" ButtonLatches* xp_native_button_latches() { return &latches; }
bool MappedInputManager::hasRemoteClick() { return latches.click != 0; }

XpHalInputPoll MappedInputManager::pollRaw() const {
  latches.click = 0;
  return gpio.pollRaw();
}

void MappedInputManager::pollFeedback() const {
  const bool pagePressed =
      SETTINGS.vibration == CrossPointSettings::VIBRATION_TOUCH_PAGE && gpio.wasCapacitivePagePressed();
  HalHaptics::feedback(SETTINGS.vibration != CrossPointSettings::VIBRATION_OFF, pagePressed, SETTINGS.hapticIntensity);
}

HomeButtonAction MappedInputManager::homeButtonAction() { return activityManager.homeButtonAction(); }
void MappedInputManager::resetHomeButtonInput() {
  const XpAppEvent event{.kind = XP_APP_RESET_HOME_INPUT};
  xp_app_event(&event);
}

bool MappedInputManager::isNavDirectionSwapped() const {
  // Touch boards always follow the rendered orientation; button-only boards keep the user toggle.
  // Home and settings render in portrait, so neither path swaps them.
  const auto orientation = renderer.getOrientation();
  return (gpio.hasTouch() || SETTINGS.frontButtonFollowOrientation) &&
         (orientation == GfxRenderer::PortraitInverted || orientation == GfxRenderer::LandscapeCounterClockwise);
}

MappedInputManager::Button MappedInputManager::mapScreenDirection(const Button button) const {
  // Rows follow GfxRenderer::Orientation's declared order.
  static constexpr Button directions[][4] = {
      {Button::Left, Button::Right, Button::Up, Button::Down},
      {Button::Down, Button::Up, Button::Left, Button::Right},
      {Button::Right, Button::Left, Button::Down, Button::Up},
      {Button::Up, Button::Down, Button::Right, Button::Left},
  };

  uint8_t direction = 0;
  switch (button) {
    case Button::ScreenLeft:
      direction = 0;
      break;
    case Button::ScreenRight:
      direction = 1;
      break;
    case Button::ScreenUp:
      direction = 2;
      break;
    case Button::ScreenDown:
      direction = 3;
      break;
    default:
      return button;
  }

  const uint8_t orientation =
      SETTINGS.frontButtonFollowOrientation ? static_cast<uint8_t>(renderer.getOrientation()) : 0;
  return directions[orientation][direction];
}

// Debounced getters only. Never poll or read touch contact as part of a layout.
extern GfxRenderer renderer;
extern HalGPIO gpio;
extern MappedInputManager mappedInputManager;
struct ButtonLayout {
  // cppcheck-suppress unusedStructMember // Rust reads Layout::front in app/buttons.rs.
  uint8_t front[4];
  // cppcheck-suppress unusedStructMember // Rust reads these four Layout fields in app/buttons.rs.
  uint8_t orientation, follow, side, sideFollow;
};
extern "C" ButtonLayout xp_native_button_layout() {
  const auto& settings = SETTINGS;
  return {{settings.frontButtonBack, settings.frontButtonConfirm, settings.frontButtonLeft, settings.frontButtonRight},
          static_cast<uint8_t>(renderer.getOrientation()),
          static_cast<uint8_t>((settings.frontButtonFollowOrientation != 0) | (gpio.hasTouch() << 1)),
          settings.sideButtonLayout,
          settings.sideButtonFollowOrientation};
}
extern "C" uint32_t xp_native_front_order() {
  const auto buttons = MappedInputManager::frontButtonsInPhysicalOrder();
  uint32_t order;
  std::memcpy(&order, buttons.data(), sizeof(order));
  return order;
}
extern "C" bool xp_native_button_probe(uint8_t slot, uint8_t edge) {
  switch (edge) {
    case 0:
      return gpio.wasPressed(slot);
    case 1:
      return gpio.wasReleased(slot);
    case 2:
      return gpio.isCapacitivePagePressed(slot);
    default:
      return gpio.isPressed(slot);
  }
}
extern "C" bool xp_native_button_back() { return mappedInputManager.wasBackGesture(); }
extern "C" bool xp_native_button_home(uint8_t home) {
  return mappedInputManager.wasHomeGesture(static_cast<HomeButtonAction>(home));
}
extern "C" bool xp_native_button_confirm() {
#if FREEINK_CAP_TOUCH
  return mappedInputManager.wasPowerConfirmClick();
#else
  return false;
#endif
}
extern "C" bool xp_native_button_power_bound() {
  return CrossPointSettings::hasPowerDoubleClick() && SETTINGS.doublePwrBtn != CrossPointSettings::IGNORE;
}
extern "C" uint32_t xp_native_button_duration(uint8_t home) {
  return mappedInputManager.getHeldTime(static_cast<HomeButtonAction>(home));
}
extern "C" void xp_native_button_haptic() {
  HalHaptics::longPress(SETTINGS.vibration == CrossPointSettings::VIBRATION_TOUCH_PAGE, SETTINGS.hapticIntensity);
}

namespace {
constexpr unsigned long TOUCH_DOWN_SELECT_DELAY_MS = 90;
constexpr unsigned long TOUCH_HELD_OVERRIDE_WINDOW_MS = 250;
}  // namespace

bool MappedInputManager::hasTouch() const { return gpio.hasTouch(); }

void MappedInputManager::rememberTouchHeldTime() const {
  touchHeldOverrideValid = true;
  touchHeldOverrideMs = gpio.lastTouchHeldMs();
  touchHeldOverrideAt = millis();
}

bool MappedInputManager::wasScreenTapped(int& x, int& y) const {
  float nx = 0.0f;
  float ny = 0.0f;
  if (!gpio.wasTouchTap(nx, ny)) return false;
  int tapX = 0;
  int tapY = 0;
  renderer.tapToLogical(nx, ny, tapX, tapY);
  // A tap on the header back button is Button::Back (wasBackGesture), not a
  // screen tap: screens that route every tap (the keyboard's key router)
  // would otherwise swallow it before their Back check.
  if (HeaderBackTapTarget::contains(tapX, tapY)) return false;
  x = tapX;
  y = tapY;
  rememberTouchHeldTime();
  return true;
}

bool MappedInputManager::wasScreenTouchPressed(int& x, int& y) const {
  float nx = 0.0f;
  float ny = 0.0f;
  if (!gpio.wasTouchDown(nx, ny)) return false;
  renderer.tapToLogical(nx, ny, x, y);
  return true;
}

bool MappedInputManager::wasScreenTouchDown(int& x, int& y) const {
  float nx = 0.0f;
  float ny = 0.0f;
  unsigned long heldMs = 0;
  if (!gpio.isTouchTapCandidate(nx, ny, heldMs)) return false;
  if (heldMs < TOUCH_DOWN_SELECT_DELAY_MS) return false;
  renderer.tapToLogical(nx, ny, x, y);
  return true;
}

bool MappedInputManager::wasScreenLongPress(int& x, int& y) const {
  float nx = 0.0f;
  float ny = 0.0f;
  if (!gpio.wasTouchLongPress(nx, ny)) return false;
  // Consuming the long-press implies acting on it: suppress the rest of the
  // contact so the finger lift can't also tap whatever the action opened.
  gpio.suppressTouchContact();
  renderer.tapToLogical(nx, ny, x, y);
  return true;
}

bool MappedInputManager::isScreenTouchHeld(int& x, int& y) const {
  // Live contact position while the finger is down (no tap-slop gate) — drag tracking.
  float nx = 0.0f;
  float ny = 0.0f;
  if (!gpio.isTouchHeldAt(nx, ny)) return false;
  renderer.tapToLogical(nx, ny, x, y);
  return true;
}

bool MappedInputManager::wasScreenTouchReleased() const { return gpio.wasTouchReleased(); }

MappedInputManager::RowTouch MappedInputManager::rowTouch(int& row, const int top, const int rowStep,
                                                          const int rowCount, const int xStart, const int xEnd,
                                                          const int rowHeight) const {
  if (rowStep <= 0 || rowCount <= 0) return RowTouch::None;
  const auto hit = [&](const int x, const int y) {
    if (x < xStart || x >= xEnd || y < top) return false;
    const int r = (y - top) / rowStep;
    if (r >= rowCount) return false;
    if (rowHeight > 0 && (y - top) % rowStep >= rowHeight) return false;
    row = r;
    return true;
  };
  int x = 0;
  int y = 0;
  if (wasScreenTouchDown(x, y) && hit(x, y)) return RowTouch::Down;
  if (wasScreenTapped(x, y) && hit(x, y)) return RowTouch::Tap;
  return RowTouch::None;
}

bool MappedInputManager::decodeSwipe(int& sx, int& sy, int& ex, int& ey) const {
  float nxs = 0.0f;
  float nys = 0.0f;
  float nxe = 0.0f;
  float nye = 0.0f;
  if (!gpio.wasSwipe(nxs, nys, nxe, nye)) return false;
  renderer.tapToLogical(nxs, nys, sx, sy);
  renderer.tapToLogical(nxe, nye, ex, ey);
  return true;
}

MappedInputManager::SwipeDir MappedInputManager::wasSwipe(int* startX, int* startY) const {
  int sx = 0;
  int sy = 0;
  int ex = 0;
  int ey = 0;
  if (!decodeSwipe(sx, sy, ex, ey)) return SwipeDir::None;
  if (startX) *startX = sx;
  if (startY) *startY = sy;
  switch (fui::swipeDirection(sx, sy, ex, ey)) {
    case fui::SwipeDir::Left:
      return SwipeDir::Left;
    case fui::SwipeDir::Right:
      return SwipeDir::Right;
    case fui::SwipeDir::Up:
      return SwipeDir::Up;
    case fui::SwipeDir::Down:
      return SwipeDir::Down;
    default:
      return SwipeDir::None;
  }
}

// Edge classification (which swipe counts as an edge gesture) lives in the
// SDK; only the MEANING of each edge — back, menu, home, light panel, and the
// home-key remap — is decided here.
bool MappedInputManager::wasEdgeSwipe(const freeink::ui::ScreenEdge edge) const {
  int sx = 0;
  int sy = 0;
  int ex = 0;
  int ey = 0;
  if (!decodeSwipe(sx, sy, ex, ey)) return false;
  const bool hit = fui::edgeSwipe(edge, sx, sy, ex, ey, renderer.getScreenWidth(), renderer.getScreenHeight());
  if (hit) rememberTouchHeldTime();
  return hit;
}

bool MappedInputManager::wasBackGesture() const {
  // Tap on the header back button (rect recorded by BaseTheme::drawHeader;
  // empty on screens without one). Folded into Button::Back alongside the
  // swipe so every activity's existing Back handling picks it up.
  float nx = 0.0f;
  float ny = 0.0f;
  if (gpio.wasTouchTap(nx, ny)) {
    int tapX = 0;
    int tapY = 0;
    renderer.tapToLogical(nx, ny, tapX, tapY);
    if (HeaderBackTapTarget::contains(tapX, tapY)) {
      rememberTouchHeldTime();
      return true;
    }
  }
  // Back = left-to-right swipe starting near the left edge. Edge-anchored so that
  // mid-screen horizontal swipes stay available to activities that consume
  // SwipeDir::Left/Right (e.g. percent selection, image viewer).
  return wasEdgeSwipe(fui::ScreenEdge::Left);
}

bool MappedInputManager::wasTopEdgeDownSwipe() const { return wasEdgeSwipe(fui::ScreenEdge::Top); }

bool MappedInputManager::wasBottomEdgeUpSwipe() const { return wasEdgeSwipe(fui::ScreenEdge::Bottom); }

bool MappedInputManager::wasMenuGesture() const { return wasTopEdgeDownSwipe(); }

bool MappedInputManager::wasReaderMenuSwipeUp() const { return gpio.hasHomeKey() && wasBottomEdgeUpSwipe(); }

bool MappedInputManager::wasHomeGesture() const {
  return wasHomeGesture(gpio.hasHomeKey() ? homeButtonAction() : HomeButtonAction::Ignore);
}

bool MappedInputManager::wasHomeGesture(const HomeButtonAction home) const {
#ifdef CROSSPOINT_SERIAL_TEST_HOOKS
  if (latches.click == static_cast<uint8_t>(RemoteButton::Home)) return true;
#endif
  return gpio.hasHomeKey() ? home == HomeButtonAction::Home : wasBottomEdgeUpSwipe();
}

bool MappedInputManager::wasLightPanelGesture() const { return wasTopEdgeDownSwipe(); }

#if FREEINK_CAP_TOUCH
bool MappedInputManager::wasPowerConfirmClick() const {
  if (!gpio.hasTouch() || SETTINGS.shortPwrBtn != CrossPointSettings::SHORT_PWRBTN::PWR_CONFIRM) return false;
  if (CrossPointSettings::hasPowerDoubleClick() && SETTINGS.doublePwrBtn != CrossPointSettings::IGNORE) return false;
  return gpio.wasReleased(HalGPIO::BTN_POWER) && gpio.getPowerButtonHeldTime() <= PowerButtonInput::LONG_PRESS_MS;
}
#endif

bool MappedInputManager::injectRemoteClick(const RemoteButton button) {
  if (gpio.wasAnyPressed() || gpio.wasAnyReleased() || gpio.isPressed(SETTINGS.frontButtonConfirm) ||
      gpio.isPressed(SETTINGS.frontButtonBack))
    return false;
  if (button == RemoteButton::None || hasRemoteClick()) return false;
  latches.click = static_cast<uint8_t>(button);
  return true;
}

bool MappedInputManager::wasPressed(const Button button) {
  const auto home = button == Button::Confirm && latches.click != static_cast<uint8_t>(RemoteButton::Confirm)
                        ? homeButtonAction()
                        : HomeButtonAction::Ignore;
  return wasPressed(button, home);
}

bool MappedInputManager::wasPressed(const Button button, const HomeButtonAction home) {
  return xp_input_button(static_cast<uint8_t>(button), 0, static_cast<uint8_t>(home), 0);
}

bool MappedInputManager::wasReleased(const Button button) {
  const auto home = button == Button::Confirm && latches.click != static_cast<uint8_t>(RemoteButton::Confirm)
                        ? homeButtonAction()
                        : HomeButtonAction::Ignore;
  return wasReleased(button, home);
}

bool MappedInputManager::wasReleased(const Button button, const HomeButtonAction home) {
  return xp_input_button(static_cast<uint8_t>(button), 1, static_cast<uint8_t>(home), 0);
}
bool MappedInputManager::wasLongPressed(const Button button, const unsigned long thresholdMs) {
  return wasLongPressed(button, thresholdMs, hasRemoteClick() ? HomeButtonAction::Ignore : homeButtonAction());
}
bool MappedInputManager::wasLongPressed(const Button button, const unsigned long thresholdMs,
                                        const HomeButtonAction home) {
  return xp_input_button(static_cast<uint8_t>(button), 2, static_cast<uint8_t>(home), thresholdMs);
}
bool MappedInputManager::isPressed(const Button button) {
  return xp_input_button(static_cast<uint8_t>(button), 3, 0, 0);
}

unsigned long MappedInputManager::getHeldTime() const {
  return getHeldTime(hasRemoteClick() ? HomeButtonAction::Ignore : homeButtonAction());
}

unsigned long MappedInputManager::getHeldTime(const HomeButtonAction home) const {
  // A mapped action has its own meaning, independent of the contact duration.
  if (hasRemoteClick() || home != HomeButtonAction::Ignore) return 0;
  if (!gpio.wasAnyPressed() && !gpio.wasAnyReleased() && touchHeldOverrideValid &&
      millis() - touchHeldOverrideAt <= TOUCH_HELD_OVERRIDE_WINDOW_MS) {
    return touchHeldOverrideMs;
  }
  touchHeldOverrideValid = false;
  return gpio.getHeldTime();
}

MappedInputManager::Labels MappedInputManager::mapLabels(const char* back, const char* confirm, const char* previous,
                                                         const char* next) const {
  // Swap previous/next labels to match the page turn direction swap in INVERTED and LANDSCAPE_CCW.
  const bool swapLabels = isNavDirectionSwapped();
  const char* leftLabel = swapLabels ? next : previous;
  const char* rightLabel = swapLabels ? previous : next;

  return mapFrontLabels(back, confirm, leftLabel, rightLabel);
}

MappedInputManager::Labels MappedInputManager::mapDirectionalLabels(const char* back, const char* confirm,
                                                                    const char* left, const char* right, const char* up,
                                                                    const char* down) const {
  const auto labelForButton = [&](const Button rawButton) {
    if (mapScreenDirection(Button::ScreenLeft) == rawButton) return left;
    if (mapScreenDirection(Button::ScreenRight) == rawButton) return right;
    if (mapScreenDirection(Button::ScreenUp) == rawButton) return up;
    if (mapScreenDirection(Button::ScreenDown) == rawButton) return down;
    return "";
  };
  return mapFrontLabels(back, confirm, labelForButton(Button::Left), labelForButton(Button::Right));
}

MappedInputManager::Labels MappedInputManager::mapFrontLabels(const char* back, const char* confirm, const char* left,
                                                              const char* right) {
  // Build the label order based on the configured hardware mapping.
  auto labelForHardware = [&](uint8_t hw) -> const char* {
    // Compare against configured logical roles and return the matching label.
    if (hw == SETTINGS.frontButtonBack) {
      return back;
    }
    if (hw == SETTINGS.frontButtonConfirm) {
      return confirm;
    }
    if (hw == SETTINGS.frontButtonLeft) {
      return left;
    }
    if (hw == SETTINGS.frontButtonRight) {
      return right;
    }
    return "";
  };

  const auto buttons = frontButtonsInPhysicalOrder();
  return {labelForHardware(buttons[0]), labelForHardware(buttons[1]), labelForHardware(buttons[2]),
          labelForHardware(buttons[3])};
}

std::array<uint8_t, 4> MappedInputManager::frontButtonsInPhysicalOrder() {
  if (BoardConfig::isOnePage()) {
    return {HalGPIO::BTN_BACK, HalGPIO::BTN_LEFT, HalGPIO::BTN_RIGHT, HalGPIO::BTN_CONFIRM};
  }
  return {HalGPIO::BTN_BACK, HalGPIO::BTN_CONFIRM, HalGPIO::BTN_LEFT, HalGPIO::BTN_RIGHT};
}

int MappedInputManager::getPressedFrontButton() const {
  // Scan the raw front buttons in hardware order.
  // This bypasses remapping so the remap activity can capture physical presses.
  if (gpio.wasPressed(HalGPIO::BTN_BACK)) {
    return HalGPIO::BTN_BACK;
  }
  if (gpio.wasPressed(HalGPIO::BTN_CONFIRM)) {
    return HalGPIO::BTN_CONFIRM;
  }
  if (gpio.wasPressed(HalGPIO::BTN_LEFT)) {
    return HalGPIO::BTN_LEFT;
  }
  if (gpio.wasPressed(HalGPIO::BTN_RIGHT)) {
    return HalGPIO::BTN_RIGHT;
  }
  return -1;
}

#ifdef ENABLE_SERIAL_CONTROL
int MappedInputManager::controlButton(Button button) const {
  const auto slot = xp_input_button(static_cast<uint8_t>(button), 4, 0, 0);
  return slot < HalGPIO::BTN_POWER ? slot : -1;
}
void MappedInputManager::suppressControlRelease(Button button) const {
  latches.suppressed |= 1u << static_cast<uint8_t>(button);
}
#endif
