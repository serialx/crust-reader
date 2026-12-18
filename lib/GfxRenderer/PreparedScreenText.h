#pragma once

#include <FreeInkUICore.h>

#include "PreparedUiLabel.h"

class PreparedGfxTarget;

// The render lock serializes a presentation from its buffered draw through its last band.
class PreparedScreenText {
 public:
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
  static bool borrow(const GfxRenderer* renderer, Lines* out);
  static bool reserve(const GfxRenderer* renderer, Lines* out, size_t capacity, size_t lines);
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
  const GfxRenderer& renderer;
  PreparedScreenText* previous;
  std::unique_ptr<Layout> layout;
  enum class Phase { Empty, Preparing, Ready, Replaying, Failed };
  Phase phase = Phase::Empty;
};
