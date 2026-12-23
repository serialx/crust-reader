#pragma once
#include <PresentationSource.h>
#include <xp_status_preview.h>
#include <xp_ui_settings.h>

#include <array>
#include <cassert>
#include <cstdio>
#include <memory>
#include <optional>
#include <string>

#include "samples.inc"

// Trace battery, USB, time, measurement, caption, layout, scan and install
// as B, U, T, M, C, L, S and I. Sensor values change at install and replay.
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
  events += 'L';
  *out = layout;
  out->screen_height = r.getScreenHeight();
  out->clock_available = available;
}

struct SleepListLeaf {
  const char* labels[4];
};
enum class WindowScreen { PopupUnderlay };
enum class Failure { None, Scan, Install, Caption };
struct ListBandPresentation {
  struct Receipt {
    PresentationSource source;
    int status, digest;
    uint16_t count;
  };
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
  enum class PopupUnderlay { None, Settings, StatusDigits } popupUnderlay{};
  XpUiPreviewDraw preview{};
  bool statusPreview(const XpUiCommand&, XpUiRect, int, StatusPreviewSample*);
  void sampleStatus();
  Failure failure{};
  bool text(const XpUiCommand& c, XpUiRect, const char* label) {
    printf("caption %s %d %d\n", label, c.rect.x, c.rect.y);
    events += 'C';
    return failure != Failure::Caption;
  }
  template <class T>
  void record(T&) {
    std::abort();
  }
  bool prepare(XpPaintedList*, int, bool);
  bool install() {
    events += 'I';
    percent = 73;
    available = true;
    return failure != Failure::Install;
  }
  bool listWindow(WindowScreen) { std::abort(); }
};
// Use the no-receipt branch of the adapter. Exercise frozen operands separately.
constexpr int slots = 2, freezePaintedRow = 0;
XpPaintedList* paintedResources(XpPaintedList* list) { return list; }
struct RustActivityAdapter {
  static bool preparePaintedList(ListBandPresentation&, const XpUiScene&, XpPaintedList&,
                                 PresentationSource::Replay = nullptr);
};
