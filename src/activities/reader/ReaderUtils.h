#pragma once

#include <BoardConfig.h>
#include <CrossPointSettings.h>
#include <GfxRenderer.h>
#include <HalGPIO.h>
#include <HalTiltSensor.h>
#include <Logging.h>
#include <xp_ui_reader.h>

#include "HapticFeedback.h"
#include "MappedInputManager.h"
#include "activities/ActivityManager.h"

namespace ReaderUtils {

static_assert(CrossPointSettings::OFF == 0 && CrossPointSettings::CHAPTER_SKIP == 1 &&
              CrossPointSettings::ORIENTATION_CHANGE == 2);
static_assert(CrossPointSettings::SHORT_PWRBTN::PAGE_TURN == 2);
static_assert(CrossPointSettings::TAP_AND_SWIPE == 0 && CrossPointSettings::TAP_ONLY == 1 &&
              CrossPointSettings::SWIPE_ONLY == 2 && CrossPointSettings::INVERTED_TAP == 3);
static_assert(CrossPointSettings::READER_MENU_OFF == 0 && CrossPointSettings::READER_MENU_TAP == 1 &&
              CrossPointSettings::READER_MENU_SWIPE_UP == 2);
static_assert(static_cast<uint8_t>(HomeButtonAction::NextPage) == 2);

// Cross-checked against Rust reader thresholds by native_back_threshold_matches_rust.
constexpr unsigned long GO_HOME_MS = 1000;
constexpr unsigned long GO_BACK_OR_HOME_MS = GO_HOME_MS;
constexpr unsigned long BOOKMARK_HOLD_MS = 400;
constexpr unsigned long BOOKMARK_MESSAGE_DURATION_MS = 2500;

inline XpUiReaderInputConfig inputConfig() {
  return {SETTINGS.longPressButtonBehavior, SETTINGS.shortPwrBtn,           SETTINGS.tiltPageTurn,
          SETTINGS.touchReaderControls,     SETTINGS.pageTurnGesture,       SETTINGS.previousPageGesture,
          SETTINGS.showReaderMenu,          SETTINGS.backShortToFileBrowser};
}

template <bool Raw>
inline const MappedInputManager& inputFrame(void* context) {
  if constexpr (Raw)
    return *static_cast<const MappedInputManager*>(static_cast<XpEpubInputQuery*>(context)->mapped);
  else
    return *static_cast<const MappedInputManager*>(context);
}

template <bool Raw>
inline XpUiReaderInputServices makeInputServices(const MappedInputManager& input) {
  return {
      const_cast<MappedInputManager*>(&input),
      [](void* context, uint32_t mask, uint8_t query, uint32_t threshold) -> uint8_t {
        const auto& frame = inputFrame<Raw>(context);
        MappedInputManager::Button button;
        switch (mask) {
          case XP_UI_BACK:
#ifndef XP_APP_TEST
            if (BoardConfig::ACTIVE.input.back == BoardConfig::ACTIVE.input.power &&
                BoardConfig::ACTIVE.input.back != BoardConfig::PIN_UNASSIGNED &&
                (query == XP_UI_READER_BUTTON_LONG ||
                 (query == XP_UI_READER_BUTTON_RELEASE &&
                  frame.getHeldTime(HomeButtonAction::Ignore) >= GO_BACK_OR_HOME_MS)))
              return false;
#endif
            button = MappedInputManager::Button::Back;
            break;
          case XP_UI_CONFIRM:
            button = MappedInputManager::Button::Confirm;
            break;
          case XP_UI_UP:
            button = MappedInputManager::Button::Up;
            break;
          case XP_UI_DOWN:
            button = MappedInputManager::Button::Down;
            break;
          case XP_UI_LEFT:
            button = MappedInputManager::Button::Left;
            break;
          case XP_UI_RIGHT:
            button = MappedInputManager::Button::Right;
            break;
          case XP_UI_POWER:
            button = MappedInputManager::Button::Power;
            break;
          case XP_UI_PAGE_BACK:
            button = MappedInputManager::Button::PageBack;
            break;
          case XP_UI_PAGE_FORWARD:
            button = MappedInputManager::Button::PageForward;
            break;
          default:
            return false;
        }
        switch (static_cast<XpUiReaderButtonQuery>(query)) {
          case XP_UI_READER_BUTTON_PRESS:
            if constexpr (Raw)
              return frame.wasPressed(button,
                                      static_cast<HomeButtonAction>(static_cast<XpEpubInputQuery*>(context)->home));
            else
              return frame.wasPressed(button);
          case XP_UI_READER_BUTTON_RELEASE:
            if constexpr (Raw)
              return frame.wasReleased(button,
                                       static_cast<HomeButtonAction>(static_cast<XpEpubInputQuery*>(context)->home));
            else
              return frame.wasReleased(button);
          case XP_UI_READER_BUTTON_LONG:
            if constexpr (Raw)
              return frame.wasLongPressed(button, threshold,
                                          static_cast<HomeButtonAction>(static_cast<XpEpubInputQuery*>(context)->home));
            else
              return frame.wasLongPressed(button, threshold);
        }
        return false;
      },
      [](void* context, uint8_t query) -> uint32_t {
        const auto& frame = inputFrame<Raw>(context);
        switch (static_cast<XpUiReaderInputQuery>(query)) {
          case XP_UI_READER_INPUT_HAS_TOUCH:
            return frame.hasTouch();
          case XP_UI_READER_INPUT_SWIPE:
            switch (frame.wasSwipe()) {
              case MappedInputManager::SwipeDir::None:
                return XP_UI_SWIPE_NONE;
              case MappedInputManager::SwipeDir::Left:
                return XP_UI_SWIPE_LEFT;
              case MappedInputManager::SwipeDir::Right:
                return XP_UI_SWIPE_RIGHT;
              case MappedInputManager::SwipeDir::Up:
                return XP_UI_SWIPE_UP;
              case MappedInputManager::SwipeDir::Down:
                return XP_UI_SWIPE_DOWN;
            }
            return XP_UI_SWIPE_NONE;
          case XP_UI_READER_INPUT_HELD_MS:
            if constexpr (Raw)
              return frame.getHeldTime(static_cast<HomeButtonAction>(static_cast<XpEpubInputQuery*>(context)->home));
            else
              return frame.getHeldTime();
          case XP_UI_READER_INPUT_TOUCH_HELD_MS:
            return gpio.lastTouchHeldMs();
          case XP_UI_READER_INPUT_TILT_NEXT:
            if constexpr (Raw) {
              static_cast<XpEpubInputQuery*>(context)->tilt = halTiltSensor.context().state;
              return 0;
            } else
              return halTiltSensor.wasTiltedForward();
          case XP_UI_READER_INPUT_TILT_PREV:
            if constexpr (Raw) {
              static_cast<XpEpubInputQuery*>(context)->tilt = halTiltSensor.context().state;
              return 0;
            } else
              return halTiltSensor.wasTiltedBack();
          case XP_UI_READER_INPUT_NAV_SWAPPED:
            return frame.isNavDirectionSwapped();
          case XP_UI_READER_INPUT_HOME_ACTION:
            if constexpr (Raw)
              return static_cast<XpEpubInputQuery*>(context)->home;
            else
              return static_cast<uint32_t>(frame.homeButtonAction());
          case XP_UI_READER_INPUT_BACK_GESTURE:
            return frame.wasBackGesture();
          case XP_UI_READER_INPUT_MENU_GESTURE:
            return frame.wasMenuGesture();
          case XP_UI_READER_INPUT_MENU_SWIPE_UP:
            return frame.wasReaderMenuSwipeUp();
        }
        return 0;
      },
      [](void* context, int32_t* x, int32_t* y) -> uint8_t {
        int tapX = 0, tapY = 0;
        if (!inputFrame<Raw>(context).wasScreenTapped(tapX, tapY)) return false;
        *x = tapX;
        *y = tapY;
        return true;
      }};
}

// Native callbacks take MappedInputManager* as their context.
inline XpUiReaderInputServices inputServices(const MappedInputManager& input) {
  return makeInputServices<false>(input);
}

// Raw callbacks require XpEpubInputQuery*, with mapped set to the returned table.context.
// Do not invoke them with table.context itself (it is the mapped-input pointer).
inline XpUiReaderInputServices inputSources(const MappedInputManager& input) { return makeInputServices<true>(input); }

inline bool gestureAllowsSwipe(const uint8_t gesture) { return xp_ui_reader_gesture(gesture) & 2; }

inline bool gestureAllowsTap(const uint8_t gesture) { return xp_ui_reader_gesture(gesture) & 1; }

inline void applyOrientation(GfxRenderer& renderer, const uint8_t orientation) {
  switch (orientation) {
    case CrossPointSettings::ORIENTATION::PORTRAIT:
      renderer.setOrientation(GfxRenderer::Orientation::Portrait);
      break;
    case CrossPointSettings::ORIENTATION::LANDSCAPE_CW:
      renderer.setOrientation(GfxRenderer::Orientation::LandscapeClockwise);
      break;
    case CrossPointSettings::ORIENTATION::INVERTED:
      renderer.setOrientation(GfxRenderer::Orientation::PortraitInverted);
      break;
    case CrossPointSettings::ORIENTATION::LANDSCAPE_CCW:
      renderer.setOrientation(GfxRenderer::Orientation::LandscapeCounterClockwise);
      break;
    default:
      break;
  }
}

struct PageTurnResult {
  bool prev;
  bool next;
  bool fromTilt;
};

inline PageTurnResult detectPageTurn(const MappedInputManager& input) {
  const auto services = inputServices(input);
  const auto config = inputConfig();
  const auto turn = xp_ui_reader_buttons(&services, &config);
  return {turn.prev != 0, turn.next != 0, turn.from_tilt != 0};
}

struct TouchPageTurn {
  bool prev;
  bool next;
  unsigned long heldMs;
};

inline TouchPageTurn detectTouchPageTurn(const GfxRenderer& renderer, const MappedInputManager& input,
                                         const bool rtlBook = false) {
  const auto services = inputServices(input);
  const auto config = inputConfig();
  const auto turn =
      xp_ui_reader_touch(&services, &config, renderer.getScreenWidth(), renderer.getScreenHeight(), rtlBook);
  return {turn.prev != 0, turn.next != 0, turn.held_ms};
}

// One helper, blocking or deferred: the async form starts the refresh and
// returns so the caller can overlap CPU work with the panel's refresh time.
// Async callers must not touch the framebuffer until
// renderer.waitRefreshComplete() and must rebuild the differential baseline
// before the next page turn (the tiled grayscale cleanup does).
inline void displayWithRefreshCycle(const GfxRenderer& renderer, int& pagesUntilFullRefresh, bool async = false) {
  int32_t remaining = pagesUntilFullRefresh;
  const auto mode = xp_ui_reader_refresh(&remaining, 0) ? HalDisplay::HALF_REFRESH : HalDisplay::FAST_REFRESH;
  if (async) {
    renderer.displayBufferAsync(mode);
  } else {
    renderer.displayBuffer(mode);
  }
  remaining = pagesUntilFullRefresh;
  if (xp_ui_reader_refresh(&remaining, 0)) remaining = SETTINGS.getRefreshFrequency();
  pagesUntilFullRefresh = remaining;
}

// Display the B/W base of a page whose grayscale pass follows. Panels that
// combine the base (Paper Mono) defer the activation so base + gray planes go
// out as one waveform — displaying the base separately makes the gray pass
// re-drive the whole text body (a visible flash). Other panels display
// normally. Same refresh-cadence bookkeeping as displayWithRefreshCycle.
inline void displayBaseWithRefreshCycle(const GfxRenderer& renderer, int& pagesUntilFullRefresh) {
  if (renderer.grayscaleCapabilities().base != HalDisplay::GrayscaleBase::Combined) {
    displayWithRefreshCycle(renderer, pagesUntilFullRefresh);
    return;
  }
  int32_t remaining = pagesUntilFullRefresh;
  const auto mode = xp_ui_reader_refresh(&remaining, 0) ? HalDisplay::HALF_REFRESH : HalDisplay::FAST_REFRESH;
  renderer.displayGrayscaleBase(mode);
  remaining = pagesUntilFullRefresh;
  if (xp_ui_reader_refresh(&remaining, 0)) remaining = SETTINGS.getRefreshFrequency();
  pagesUntilFullRefresh = remaining;
}

struct BackNavCallback {
  void* ctx;
  void (*fn)(void*);
};

// Returns true if the back button was consumed (caller should return).
// Long press (>= GO_BACK_OR_HOME_MS):
// - default: go to file browser
// - with backShortToFileBrowser: go home
// Short press (< GO_BACK_OR_HOME_MS):
// - default: go home
// - with backShortToFileBrowser: go to file browser.
inline bool handleBackNavigation(const MappedInputManager& mappedInput, ActivityManager& activityManager,
                                 const char* filePath, BackNavCallback goHome) {
  const auto services = inputServices(mappedInput);
  switch (xp_ui_reader_back(&services, SETTINGS.backShortToFileBrowser)) {
    case 1:
      activityManager.goToFileBrowser(filePath);
      return true;
    case 2:
      goHome.fn(goHome.ctx);
      return true;
    default:
      return false;
  }
}

}  // namespace ReaderUtils
