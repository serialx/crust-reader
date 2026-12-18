#pragma once

#include <GfxRenderer.h>

#include <memory>

class PreparedUiLabel {
 public:
  struct NativeBox {
    int x, y, centerWidth, height;
  };
  bool prepareNative(const GfxRenderer& renderer, int font, const char* text, int limit, const NativeBox& box);
  bool preparePlain(const GfxRenderer& renderer, int font, int x, int y, const char* text, bool black,
                    EpdFontFamily::Style style, bool rotated);
  bool prepare(const GfxRenderer& renderer, const XpUiCommand& command, const char* text, bool clockwise = false);
  const char* singleLine() const { return count == 1 ? bytes : ""; }
  void draw(const GfxRenderer& renderer) const;
  bool prepareFlashPaint(const GfxRenderer& renderer);

 private:
  bool allocateLines(size_t capacity, size_t lines);
  bool layout(const GfxRenderer& renderer, const char* text, int limit, int maxLines, bool wrap);
  friend class PreparedScreenText;
  struct Position {
    int x, y, font;
    int16_t inkWidth;
  };
  void place(const GfxRenderer& renderer, size_t index, int x, int y, const char* line);
  // A single allocation holds the coordinates followed by the packed UTF-8 lines.
  std::unique_ptr<Position[]> positions;
  char* bytes = nullptr;
  size_t count = 0;
  int font = 0;
  EpdFontFamily::Style style = EpdFontFamily::REGULAR;
  bool black = true;
  bool rotated = false;
};
