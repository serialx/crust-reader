#include "TextSettingsPreview.h"

#include <Epub/hyphenation/Hyphenator.h>
#include <GfxRenderer.h>
#include <I18n.h>
#include <Logging.h>
#include <xp_page_paint.h>

#include "CrossPointSettings.h"
#include "fontIds.h"
const XpParaAllocator* paragraphPhysicalAllocator();

namespace textsettings {
Preview::Preview(int fontId) {
  key.font_id = fontId;
  key.point_size = SETTINGS.fontPointSize;
  key.margin = SETTINGS.screenMargin;
  key.alignment = SETTINGS.paragraphAlignment;
  key.paragraph_gap = SETTINGS.extraParagraphSpacing != 0;
  key.indent = SETTINGS.paragraphIndentSpaces;
  key.tracking = SETTINGS.getCharacterSpacing();
  key.word_spacing = SETTINGS.wordSpacing;
  key.focus = SETTINGS.focusReadingEnabled != 0;
  key.hyphenation = SETTINGS.hyphenationEnabled != 0;
}

Preview::Preview(const GfxRenderer& renderer, int padding, int labelGap, Rect bounds)
    : Preview(SETTINGS.getReaderFontId()) {
#ifdef XP_PAGE_CODEC_TEST
  key.compression = SETTINGS.getReaderLineCompression();
  constexpr uint8_t spacing = 0;
  constexpr bool sd = false;
#else
  const auto spacing = SETTINGS.lineSpacing;
  const bool sd = SETTINGS.sdFontFamilyName[0] != 0;
#endif
  lineHeight = xp_ui_text_preview_geometry({static_cast<int16_t>(bounds.x), static_cast<int16_t>(bounds.y),
                                            static_cast<int16_t>(bounds.width), static_cast<int16_t>(bounds.height)},
                                           padding, labelGap, UI_10_FONT_ID, renderer.getFontMap().raw(), spacing, sd,
                                           &key, &geometry);
}
void Preview::drawCaption(const GfxRenderer& renderer, const char* caption) const {
  if (geometry.caption_visible) renderer.drawText(UI_10_FONT_ID, geometry.caption.x, geometry.caption.y, caption);
}
void Preview::layOut(const GfxRenderer& renderer, PreviewLayout& layout) {
  if (!geometry.text_visible) return;
  layout.arena.reset(xp_ui_text_preview_pack(
      &key, &geometry, lineHeight, renderer.getFontMap().raw(), paragraphPhysicalAllocator(),
      I18N.get(StrId::STR_FONT_PREVIEW_TEXT), Hyphenator::preferredLanguageId(),
      renderer.getFontCacheManager() != nullptr, &layout.key, layout.arena.release(), &layout.size));
  if (!layout.arena) {
    LOG_ERR("TXT", "Cannot build text preview page");
    return;
  }
  layout.key = key;
  page = &layout;
}
bool Preview::drawPage(const GfxRenderer& renderer) const {
  if (!page) return true;
  XpPageTarget target;
  renderer.pageTarget(target);
  const XpPagePaint request{key.font_id, geometry.text.x, geometry.text.y, 0, nullptr, nullptr, 0, 0};
  const auto status = xp_page_paint(page->arena.get(), page->size, &target, &request);
  if (status) LOG_ERR("GFX", "Invalid page render (%u)", static_cast<unsigned>(status));
  return status == 0;
}
void renderPreview(const GfxRenderer& renderer, PreviewLayout& layout, int padding, int labelGap, Rect bounds,
                   const char* caption) {
  Preview preview(renderer, padding, labelGap, bounds);
  preview.drawCaption(renderer, caption);
  preview.layOut(renderer, layout);
  preview.drawPage(renderer);
}
}  // namespace textsettings
