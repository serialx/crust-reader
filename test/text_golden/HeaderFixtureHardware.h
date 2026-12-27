#pragma once

struct Clock {
  uint32_t samples = 0;
  bool valid = true;
  int fixedMinute = -1;
  static inline uint32_t tick;
  XpHalClock state{};
  void reset() {
    const XpHalCalendar before{2026, 1, 1, 12, 34, 55};
    state = {xp_hal_clock_epoch(&before), 1000, true, true};
    samples = 0;
    tick = 10999;
  }
  XpHalClock* readContext(XpHalClockServices& services) {
    ++samples;
    services = {nullptr, nullptr, [] { return tick++; }};
    return &state;
  }
  bool isAvailable() const { return true; }
  bool formatTime(char* out, size_t len, bool twelve) {
    ++samples;
    if (fixedMinute >= 0) return valid && xp_hal_clock_format(out, len, twelve, fixedMinute / 60, fixedMinute % 60);
    const XpHalClockServices services{nullptr,
                                      [](void*, XpHalCalendar* date) {
                                        *date = {2026, 1, 1, 12, 35, 5};
                                        return true;
                                      },
                                      [] { return tick++; }};
    int64_t utc;
    if (!valid) return false;
    assert(xp_hal_clock_read(&state, &services, &utc));
    return xp_hal_clock_format(out, len, twelve, utc / 3600 % 24, utc / 60 % 60);
  }
} halClock;

struct {
  unsigned samples = 0;
  unsigned percent = 63;
  XpHalBattery* batteryContext(XpHalBatteryServices& services, bool& gauge) {
    static XpHalBattery filter;
    filter = {};
    gauge = false;
    services = {
        this, [] { return 0u; }, [](void*, uint16_t*) { return false; },
        [](void* raw) { return static_cast<uint16_t>(static_cast<decltype(this)>(raw)->getBatteryPercentage()); }};
    return &filter;
  }
  unsigned getBatteryPercentage() {
    ++samples;
    return percent;
  }
} powerManager;
struct {
  unsigned samples = 0;
  bool charging = true;
  bool isUsbConnected() {
    ++samples;
    return charging;
  }
  bool touch = false;
  bool hasTouch() const { return touch; }
} gpio;
struct CrossPointSettings {
  enum class HIDE_BATTERY_PERCENTAGE { HIDE_ALWAYS, SHOW };
  static constexpr unsigned CLOCK_DST_MODE_COUNT = 3;
};
struct {
  bool clockShowInHeader = true, clockHasBeenSynced = true;
  uint8_t clockFormat = 0, clockDst = 0;
  CrossPointSettings::HIDE_BATTERY_PERCENTAGE hideBatteryPercentage = CrossPointSettings::HIDE_BATTERY_PERCENTAGE::SHOW;
} SETTINGS;
struct UITheme {
  static const UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  static inline const ThemeMetrics* metrics = &BaseMetrics::values;
  Rect getHeaderRect(const GfxRenderer& renderer, bool, bool) const {
    return Rect{0, metrics->topPadding, renderer.getScreenWidth(), metrics->headerHeight};
  }
  const ThemeMetrics& getMetrics() const { return *metrics; }
};
static fui::ThemeTokens& fixtureHeaderTokens() {
  static auto tokens = fui::themeTokensForLineHeight(20);
  return tokens;
}
const fui::ThemeTokens& refreshSharedUiThemeTokens(const fui::GfxRendererTarget&) { return fixtureHeaderTokens(); }
[[maybe_unused]] const fui::ThemeTokens& refreshSharedUiThemeTokens(int16_t) { return fixtureHeaderTokens(); }
