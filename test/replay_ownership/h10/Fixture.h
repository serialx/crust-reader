#pragma once
#include <xp_status_preview.h>
#include <xp_ui.h>

#include <array>
#include <cassert>
#include <cstdio>
#include <memory>
#include <optional>
#include <string>

class GfxRenderer;
#include "samples.inc"

// Trace battery, USB, time and measurement
// as B, U, T, M.
static std::string events;
static unsigned percent;
static bool available;
struct {
  unsigned getBatteryPercentage() {
    events += 'B';
    return percent;
  }
} powerManager;
struct {
  bool isUsbConnected() {
    events += 'U';
    return percent == 73;
  }
} gpio;
struct {
  bool isAvailable() { return available; }
  bool formatTime(char* out, size_t n, bool twelve) {
    events += 'T';
    snprintf(out, n, "%s", twelve ? "1:02 PM" : "09:45");
    return true;
  }
} halClock;
struct {
  bool clockShowInHeader = true;
  int clockFormat = 0;
  uint8_t frontButtonBack = 2, frontButtonConfirm = 3, frontButtonLeft = 1, frontButtonRight = 0;
} SETTINGS;
struct MappedInputManager {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  bool swapped{};
  bool isNavDirectionSwapped() const { return swapped; }
  static auto frontButtonsInPhysicalOrder() { return std::array{0, 1, 2, 3}; }
  Labels mapLabels(const char*, const char*, const char*, const char*) const;
  static Labels mapFrontLabels(const char*, const char*, const char*, const char*);
} mappedInputManager;

struct Rect {
  int x, y, width, height;
};
namespace freeink {
struct Icon {};
namespace ui {
struct Rect {
  int width;
  bool empty() const { return width <= 0; }
};
enum class Rotation { None };
struct GfxRendererTarget {
  enum { FONT_SMALL, FONT_BODY, FONT_TITLE, FONT_LABEL };
  explicit GfxRendererTarget(const GfxRenderer&) {}
  void setFont(int, int) {}
};
struct TextStyle {
  int font = GfxRendererTarget::FONT_TITLE;
  Rotation rotation = Rotation::None;
  int maxLines = 1;
  bool bold = true;
};
int bitmapFromIcon(const Icon&) { return 1; }
}  // namespace ui
}  // namespace freeink
namespace fui = freeink::ui;
namespace EpdFontFamily {
enum Style { REGULAR, BOLD };
}
constexpr int SMALL_FONT_ID = 1, UI_10_FONT_ID = 2;
struct Fonts {
  int bodyFontId, titleFontId;
} fonts{3, 4};
Fonts uiScaleSpec() { return fonts; }
std::atomic<unsigned> fontTableGeneration{7};
static std::string measured, painted;
class GfxRenderer {
 public:
  int getScreenWidth() const { return 528; }
  int getScreenHeight() const { return 792; }
  int getTextWidth(int, const char*) const { return 65; }
  std::string truncatedText(int, const char*, int, int) const {
    events += 'M';
    return measured;
  }
} renderer;
struct RecordingUiTarget {
  virtual void text(fui::Rect, const char* line, fui::TextStyle) { painted = line; }
};
struct UiPlanMetrics {
  static std::unique_ptr<char[]> fitTitle(const GfxRenderer&, int, const char*, int, int) { std::abort(); }
};

struct Props {
  struct {
    struct {
      const char* label;
      bool charging;
    } battery;
    const char* clockText;
  } status;
};
struct BaseTheme {
  int kind{};
  int homeThemeKind() const { return kind; }
  static inline Rect headerBand{};
  static Rect prepareHeader(const GfxRenderer&, Rect band, const char*, const char*, bool, fui::GfxRendererTarget&,
                            Props& props, const HeaderSample* s) {
    static char label[8];
    snprintf(label, sizeof(label), "%u%%", unsigned(s->percentage));
    props.status = {{label, s->charging}, s->clock};
    headerBand = band;
    return band;
  }
  void drawButtonHints(GfxRenderer&, const char* a, const char* b, const char* c, const char* d) const {
    printf("hints %s/%s/%s/%s\n", a, b, c, d);
  }
} GUI;
struct PreparedHeader {
  Props props{};
  Rect band{};
  char percentage[8]{}, clock[10]{};
  void capture(const GfxRenderer&, Rect, const char*, const char*, bool, const HeaderSample*);
  void setTrailingIcon(int) {}
  void paint(const GfxRenderer&, XpUiCommand*) const {
    auto& s = props.status;
    printf("header %s %d %s\n", s.battery.label, s.battery.charging, s.clockText);
  }
};
template <class T, class... Args>
auto makeUniqueNoThrow(Args&&... args) {
  return std::make_unique<T>(std::forward<Args>(args)...);
}

struct CrossPointSettings {
  enum STATUS_BAR_TITLE { BOOK_TITLE, CHAPTER_TITLE, HIDE_TITLE };
};
struct UITheme {
  int buttonHintsHeight = 32;
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  auto& getMetrics() { return *this; }
  int getStatusBarHeight() { return 26; }
  Rect getHeaderRect(const GfxRenderer&, bool front, bool side) { return {5, 6, front ? 70 : 0, side ? 0 : 8}; }
};
#define tr(name) #name
static XpEpubStatusFacts layout;
void captureStatusLayout(const GfxRenderer& r, XpEpubStatusFacts* out, const uint8_t*) {
  *out = layout;
  out->screen_height = r.getScreenHeight();
  out->clock_available = available;
}

struct ListBandPresentation {
  GfxRenderer& renderer;
  using Paint = void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect);
  using Release = void (*)(void*);
  bool stamp(Paint f, void* p, const XpUiCommand& c, XpUiRect clip, Release release = nullptr) {
    f(p, nullptr, &c, clip);
    if (release) release(p);
    return true;
  }
  XpUiCommand* homeTitle{};
  const HeaderSample* saved{};
  std::optional<HeaderSample> sampledHeader;
  const HeaderSample* savedHeader() const { return saved; }
  const HeaderSample& headerSample();
  bool screenHeader(const XpUiCommand&, XpUiRect, const char*, const char*, bool, const freeink::Icon* = nullptr,
                    const HeaderSample* = nullptr, bool = false);
  bool captureHeader(Paint, void*, const XpUiCommand&, XpUiRect, Release);
  bool footer(const XpUiCommand&, XpUiRect, MappedInputManager::Labels);
};
