// The physical leaves record each read in order. Numeric sentinels distinguish
// the board, input, sensor and installed theme even across a failed reload.
#include <xp_button_hints.h>
#include <xp_ui_home.h>
#include <xp_ui_keyboard.h>
#include <xp_ui_network.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cstdio>
#include <cstring>
#include <string>
#include <utility>
#include <vector>

#include "StatusPreviewSample.h"
#include "metrics.inc"

namespace {
constexpr int UI_10_FONT_ID = 106, UI_12_FONT_ID = 126, SMALL_FONT_ID = 84, NOTOSANS_18_FONT_ID = 181;
struct Frame {
  uint8_t kind, angle;
  bool touch, inverted, edge;
  int pass;
};
Frame frame;
struct Row {
  std::string caller, reads;
  std::vector<int> values;
  bool operator==(const Row&) const = default;
};
std::vector<Row> rows;
void enter(const char* name) { rows.push_back({name, {}, {}}); }
void read(const char* name) { rows.back().reads += std::string(name) + " "; }
void save(std::initializer_list<int> values) {
  auto& v = rows.back().values;
  v.insert(v.end(), values);
}
void save(XpUiRect r) { save({r.x, r.y, r.w, r.h}); }
void popup(const XpUiDictionaryPopup& p) {
  save(p.screen);
  save({p.font, p.margin_x, p.margin_y, p.frame, p.radius, p.text_y, std::bit_cast<int>(p.top_ratio), p.bold,
        p.inverted});
}

struct GfxRenderer {
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  Orientation getOrientation() const {
    read("rotation");
    return Orientation(frame.angle);
  }
  int getScreenWidth() const {
    read("width");
    return frame.angle % 2 ? 792 : 528;
  }
  int getScreenHeight() const {
    read("height");
    return frame.angle % 2 ? 528 : 792;
  }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) const {
    read("insets");
    int i = frame.angle;
    for (auto p : {t, r, b, l}) *p = 4 + 3 * (i++ % 4);
  }
} renderer, *target = &renderer;

struct UITheme {
  static UITheme& getInstance() {
    static UITheme instance;
    return instance;
  }
  const ThemeMetrics& getMetrics() {
    read("metrics");
    static constexpr ThemeMetrics all[]{BaseMetrics::values, LyraMetrics::values, Lyra3CoversMetrics::values,
                                        RoundedRaffMetrics::values};
    metrics = all[frame.kind];
    if (frame.touch) metrics.buttonHintsHeight = 0;
    return metrics;
  }
  ThemeMetrics metrics;
  static Rect getContentArea(const GfxRenderer&);
  Rect getScreenSafeArea(const GfxRenderer&, bool, bool = false);
  uint8_t homeThemeKind() const {
    read("installed");
    return frame.kind;
  }
};
auto& GUI = UITheme::getInstance();
XpUiRect rect(Rect r) { return {int16_t(r.x), int16_t(r.y), int16_t(r.width), int16_t(r.height)}; }
struct {
  bool isInverted() const {
    read("inverted");
    return frame.inverted;
  }
} display;
namespace BoardConfig {
struct {
  int cornerRadius = 19, bottomCornerRadius = 0, tabBarHeightPct = 93, tabBarWidthPct = 86, tabBarOffsetY = -7;
} ACTIVE;
bool hasTouch() {
  read("board-touch");
  return frame.touch;
}
bool isOnePage() {
  read("wiring");
  return frame.edge;
}
}  // namespace BoardConfig
struct HalGPIO {
  enum { BTN_BACK = 9, BTN_CONFIRM = 5, BTN_LEFT = 7, BTN_RIGHT = 3 };
  bool hasTouch() const {
    read("gpio-touch");
    return frame.touch;
  }
  bool hasEdgeSideButtons() const {
    read("edge");
    return frame.edge;
  }
  bool deviceIsX3() const {
    read("board");
    return !frame.edge;
  }
  bool isUsbConnected() const {
    read("usb");
    return frame.inverted;
  }
} gpio;
struct {
  uint16_t getBatteryPercentage() const {
    read("battery");
    return 40 + rows.back().reads.size();
  }
} powerManager;
struct {
  bool isAvailable() const {
    read("available");
    return !frame.edge;
  }
  bool formatTime(char* out, size_t n, bool twelve) const {
    read("clock");
    snprintf(out, n, "%s", twelve ? "01:59" : "13:59");
    return frame.touch;
  }
} halClock;
struct CrossPointSettings {
  enum { ROUNDEDRAFF = 3 };
  uint8_t frontButtonBack, frontButtonConfirm, frontButtonLeft, frontButtonRight;
  bool frontButtonFollowOrientation, libraryRecentOpenedOnly, clockShowInHeader;
  int uiTheme, clockFormat;
  uint16_t keyboardLayouts;
  uint8_t sideButtonLayout = 0, sideButtonFollowOrientation = 0;
} SETTINGS;
struct MappedInputManager {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  static std::array<uint8_t, 4> frontButtonsInPhysicalOrder();
  bool isNavDirectionSwapped() const;
  static Labels mapFrontLabels(const char*, const char*, const char*, const char*);
  Labels mapLabels(const char*, const char*, const char*, const char*) const;
  bool hasTouch() const {
    read("input-touch");
    return frame.touch;
  }
} mappedInputManager, *mapped = &mappedInputManager;
#include "board.inc"

struct Scale {
  int bodyFontId, smallFontId, titleFontId;
};
Scale uiScaleSpec() {
  read("fonts");
  return {21 + frame.pass, 11 + frame.pass, 35 + frame.pass};
}
struct {
  uint8_t getLanguage() const {
    read("language");
    return 7 + frame.pass;
  }
} I18N;
struct PreparedScreenText {
  static bool preparingOrReplaying(const GfxRenderer&) {
    read("prepared");
    return frame.pass != 0;
  }
  static bool replaying(const GfxRenderer&) {
    read("replay");
    return frame.pass == 2;
  }
};
#define XP_UI_PREPARED_TEXT 1

struct Tokens {
  uint8_t listRowRadius;
  struct {
    bool bold;
  } bodyText;
} tokens;
void refreshSharedUiThemeTokens(int16_t height) {
  read("refresh");
  tokens = {uint8_t(height), {frame.inverted}};
}
struct Cell {
  const Tokens* load(std::memory_order) {
    read("acquire");
    return &tokens;
  }
};
Cell sharedUiThemeCell() { return {}; }

namespace parent {
#include "parent.inc"
#include "walk.inc"
}  // namespace parent
namespace live {
#include "live.inc"
#include "walk.inc"
}  // namespace live
}  // namespace

extern "C" int compare_inputs() {
  unsigned cases = 0;
  for (uint8_t kind : {0, 1, 2, 3})
    for (uint8_t angle : {0, 1, 2, 3})
      for (bool touch : {false, true})
        for (bool inverted : {false, true})
          for (bool edge : {false, true})
            for (int pass : {0, 1, 2}) {
              frame = {kind, angle, touch, inverted, edge, pass};
              BoardConfig::ACTIVE.bottomCornerRadius = touch ? 13 : 0;
              // Keep the configured theme different from the installed one.
              SETTINGS = {9, 3, 5, 7, pass != 1, inverted, pass != 0, (kind + 1) % 4, int(touch), uint16_t(50 + pass)};
              tokens = {};
              parent::walk();
              auto expected = std::move(rows);
              rows.clear();
              tokens = {};
              live::walk();
              if (expected.size() != rows.size()) return 1;
              for (size_t i = 0; i < rows.size(); ++i) {
                if (expected[i] == rows[i]) continue;
                fprintf(stderr, "%s at case %u: expected [%s], got [%s]\n", expected[i].caller.c_str(), cases,
                        expected[i].reads.c_str(), rows[i].reads.c_str());
                const auto& a = expected[i].values;
                const auto& b = rows[i].values;
                for (size_t j = 0; j < std::min(a.size(), b.size()); ++j)
                  if (a[j] != b[j]) fprintf(stderr, "field %zu: %d != %d\n", j, a[j], b[j]);
                return 1;
              }
              rows.clear();
              ++cases;
            }
  printf("%u frames matched the J5G values and ordered physical reads\n", cases);
  return 0;
}
