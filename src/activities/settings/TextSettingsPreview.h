#pragma once
#include <xp_ui_text_settings.h>

#include <memory>
#include <span>

#include "components/themes/BaseTheme.h"
class GfxRenderer;
class MappedInputManager;
namespace textsettings {
void storage(GfxRenderer&, MappedInputManager&, uint8_t operation, void* storage, void* data);
struct Buffered {
  const XpUiCommand* command;
  XpUiRect clip;
  const char* label;
  int16_t padding, gap;
};
struct PreviewLayout {
  std::unique_ptr<uint8_t[]> arena;
  size_t size = 0;
  std::span<const uint8_t> sourceBytes() const { return {arena.get(), size}; }
  XpUiTextPreviewKey key{};
};
struct Preview {
  XpUiTextPreviewKey key{};
  XpUiTextPreviewGeometry geometry{};
  int lineHeight = 0;
  const PreviewLayout* page = nullptr;
  explicit Preview(int fontId);
  Preview(const GfxRenderer&, int padding, int labelGap, Rect bounds);
  void layOut(const GfxRenderer&, PreviewLayout&);
  void drawCaption(const GfxRenderer&, const char* caption) const;
  bool drawPage(const GfxRenderer&) const;
};
void renderPreview(const GfxRenderer&, PreviewLayout&, int previewPadding, int labelGap, Rect bounds,
                   const char* caption);
}  // namespace textsettings
