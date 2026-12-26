// ReaderUtils helpers used only by the fd624d61d host oracles.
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

inline bool gestureAllowsSwipe(const uint8_t gesture) { return gesture == 0 || gesture == 2; }

inline bool gestureAllowsTap(const uint8_t gesture) { return gesture == 0 || gesture == 1 || gesture == 3; }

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
