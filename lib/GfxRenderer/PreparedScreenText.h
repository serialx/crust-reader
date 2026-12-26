#pragma once

#include <FreeInkUICore.h>

#include "PreparedUiLabel.h"

class PreparedGfxTarget;

// Ordered pass shared with app/text_paint/cursor.rs. The native renderer
// owns the typed storage. Only the cursor selects rows and accepts the end.
struct XpPreparedCursor {
  struct Index {
    size_t len, offset;
  };
  struct Streams {
    Index labels{}, metrics{};
  };
  enum class Phase : uint32_t { Empty, Preparing, Ready, Replaying, Failed };
  enum class Row : uint8_t { Label, Metric, End };
  Streams* streams;
  Phase phase;
};
extern "C" size_t xp_prepared_take(XpPreparedCursor*, XpPreparedCursor::Row);

// The render lock serializes a presentation from its buffered draw through its last band.
class PreparedScreenText {
 public:
  XpPreparedCursor* state() { return &cursor; }
  static PreparedScreenText* from(XpPreparedCursor* state) {
    static_assert(std::is_standard_layout_v<PreparedScreenText>);
    return reinterpret_cast<PreparedScreenText*>(state);
  }
  explicit PreparedScreenText(const GfxRenderer& renderer);
  ~PreparedScreenText();
  PreparedScreenText(const PreparedScreenText&) = delete;
  PreparedScreenText& operator=(const PreparedScreenText&) = delete;
  void beginPreparation();
  bool beginBand();
  bool prepareFlashPaint();
  // Label storage belongs to the active pass. An empty label still consumes a slot.
  struct Lines {
    PreparedUiLabel* slot;
    void* positions;
    char* bytes;
    size_t* count;
    int font;
    uint8_t style;
    bool black;
  };
#if defined(XP_APP_TEST) || XP_UI_PREPARED_TEXT
  static PreparedScreenText* current(const GfxRenderer& renderer) { return renderer.preparedText; }
#endif
  bool lines(size_t index, Lines* out);
  static bool reserve(Lines* out, size_t capacity, size_t lines);
  static bool replayNext(const GfxRenderer& renderer);
  static bool replaying(const GfxRenderer& renderer);
  static bool preparingOrReplaying(const GfxRenderer& renderer);
  bool finishPass();
  static bool native(const GfxRenderer& renderer, int font, const char* text, int limit,
                     const PreparedUiLabel::NativeBox& box);
  void plain(int font, int x, int y, const char* text, bool black, EpdFontFamily::Style style, bool rotated);
  static bool paint(const GfxRenderer& renderer, const XpUiCommand& command, const char* text, bool clockwise = false);

 private:
  friend class PreparedGfxTarget;
  enum class MetricKind : uint8_t { Size, LineHeight, InkBounds };
  struct Metric {
    freeink::ui::Rect value{};
    MetricKind kind{};
  };
  static Metric* widgetMetric(const GfxRenderer& renderer, MetricKind kind, bool& measure);
  PreparedUiLabel* next();
  struct Layout;
  Layout* layout() const;
  XpPreparedCursor cursor{};
  const GfxRenderer* owner;
  PreparedScreenText* previous;
};
