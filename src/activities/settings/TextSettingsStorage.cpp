#include <GfxRenderer.h>
#include <I18n.h>

#include "CrossPointSettings.h"
#include "SdCardFontSystem.h"
#include "TextSettingsPreview.h"
#include "components/OptionPopup.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"

namespace {
static_assert(sizeof(XpUiTextState) == 180 && alignof(XpUiTextState) == 4);
static_assert(offsetof(XpUiTextState, tabs) == 0);
static_assert(offsetof(XpUiTextState, last_repeat) == 160);
static_assert(offsetof(XpUiTextState, font_count) == 164);
static_assert(offsetof(XpUiTextState, size_count) == 166);
static_assert(offsetof(XpUiTextState, family) == 168);
static_assert(offsetof(XpUiTextState, size) == 172);
static_assert(offsetof(XpUiTextState, tab) == 176);
static_assert(offsetof(XpUiTextState, started_on_tabs) == 177);
static_assert(offsetof(XpUiTextState, language) == 178);
static_assert(offsetof(XpUiTextState, publisher_enabled) == 179);
static_assert(sizeof(XpUiTextLayout) == 92 && alignof(XpUiTextLayout) == 4);
static_assert(offsetof(XpUiTextLayout, theme) == 0);
static_assert(offsetof(XpUiTextLayout, bezel) == 72);
static_assert(offsetof(XpUiTextLayout, preview_percent) == 80);
static_assert(offsetof(XpUiTextLayout, preview_padding) == 82);
static_assert(offsetof(XpUiTextLayout, side_padding) == 84);
static_assert(offsetof(XpUiTextLayout, tab_spacing) == 86);
static_assert(offsetof(XpUiTextLayout, underline) == 88);
static_assert(offsetof(XpUiTextLayout, full_slot) == 90);
static_assert(offsetof(XpUiTextLayout, reserved) == 91);
static_assert(sizeof(XpUiTextValues) == 11 && alignof(XpUiTextValues) == 1);
static_assert(offsetof(XpUiTextValues, fields) == 0);
static_assert(sizeof(XpUiTextEdit) == 8 && alignof(XpUiTextEdit) == 4);
static_assert(offsetof(XpUiTextEdit, value) == 0);
static_assert(offsetof(XpUiTextEdit, kind) == 4);
static_assert(offsetof(XpUiTextEdit, field) == 5);
static_assert(offsetof(XpUiTextEdit, count) == 6);
static_assert(offsetof(XpUiTextEdit, selected) == 7);
static_assert(sizeof(XpUiTextPreviewKey) == 32 && alignof(XpUiTextPreviewKey) == 4);
static_assert(offsetof(XpUiTextPreviewKey, font_id) == 0);
static_assert(offsetof(XpUiTextPreviewKey, point_size) == 4);
static_assert(offsetof(XpUiTextPreviewKey, margin) == 8);
static_assert(offsetof(XpUiTextPreviewKey, width) == 12);
static_assert(offsetof(XpUiTextPreviewKey, height) == 16);
static_assert(offsetof(XpUiTextPreviewKey, compression) == 20);
static_assert(offsetof(XpUiTextPreviewKey, alignment) == 24);
static_assert(offsetof(XpUiTextPreviewKey, paragraph_gap) == 25);
static_assert(offsetof(XpUiTextPreviewKey, indent) == 26);
static_assert(offsetof(XpUiTextPreviewKey, tracking) == 27);
static_assert(offsetof(XpUiTextPreviewKey, word_spacing) == 28);
static_assert(offsetof(XpUiTextPreviewKey, focus) == 29);
static_assert(offsetof(XpUiTextPreviewKey, hyphenation) == 30);
static_assert(offsetof(XpUiTextPreviewKey, reserved) == 31);
static_assert(sizeof(XpUiTextPreviewGeometry) == 28 && alignof(XpUiTextPreviewGeometry) == 4);
static_assert(offsetof(XpUiTextPreviewGeometry, caption) == 0);
static_assert(offsetof(XpUiTextPreviewGeometry, text) == 8);
static_assert(offsetof(XpUiTextPreviewGeometry, advance) == 16);
static_assert(offsetof(XpUiTextPreviewGeometry, gap) == 20);
static_assert(offsetof(XpUiTextPreviewGeometry, caption_visible) == 24);
static_assert(offsetof(XpUiTextPreviewGeometry, text_visible) == 25);
static_assert(offsetof(XpUiTextPreviewGeometry, reserved) == 26);
static_assert(static_cast<int>(XP_UI_TEXT_FAMILY) > static_cast<int>(XP_UI_SCROLL) &&
              XP_UI_TEXT_SIZE == XP_UI_TEXT_FAMILY + 1 && XP_UI_TEXT_SAVE == XP_UI_TEXT_SIZE + 1 &&
              XP_UI_TEXT_OPTIONS == XP_UI_TEXT_SAVE + 1);

static_assert(CrossPointSettings::WORD_SPACING_MIN == 50 && CrossPointSettings::WORD_SPACING_MAX == 200 &&
              CrossPointSettings::WORD_SPACING_STEP == 25);
static_assert(CrossPointSettings::SCREEN_MARGIN_MIN == 5 && CrossPointSettings::SCREEN_MARGIN_MAX == 40 &&
              CrossPointSettings::SCREEN_MARGIN_STEP == 5);
}  // namespace

namespace textsettings {
namespace {
// Only physical dimensions and the oriented bezel enter DeviceContext::safeRect.
freeink::ui::Rect textSafeRect(const GfxRenderer& renderer) {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  freeink::ui::DeviceContext device;
  device.width = int16_t(renderer.getScreenWidth());
  device.height = int16_t(renderer.getScreenHeight());
  device.safeArea = {int16_t(top), int16_t(right), int16_t(bottom), int16_t(left)};
  return device.safeRect();
}

enum class Operation : uint8_t { Construct, Release, Layout = 3, Paint, VectorFont };
static_assert(sizeof(SETTINGS.sdFontFamilyName) == 32 && CrossPointSettings::BUILTIN_FONT_COUNT == 1 &&
              CrossPointSettings::NOTOSANS == 0);
struct TextStorage {
  OptionPopup popup;
  PreviewLayout preview;
};
#if UINTPTR_MAX == UINT32_MAX
static_assert(sizeof(TextStorage) <= 752 && alignof(TextStorage) <= alignof(uint32_t));
#else
static_assert(sizeof(TextStorage) == 800 && alignof(TextStorage) == 8);
#endif
}  // namespace

void storage(GfxRenderer& renderer, MappedInputManager& input, uint8_t operation, void* raw, void* data) {
  auto* slot = static_cast<TextStorage*>(raw);
  switch (static_cast<Operation>(operation)) {
    case Operation::Construct:
      ::new (slot) TextStorage{};
      *static_cast<void**>(data) = &slot->popup;
      return;
    case Operation::Release:
      std::destroy_at(slot);
      return;
    case Operation::Layout: {
      auto& layout = *static_cast<XpUiTextLayout*>(data);
      const auto safe = textSafeRect(renderer);
      layout.bezel = {safe.x, safe.y, safe.width, safe.height};
      const auto& m = UITheme::getInstance().getMetrics();
      layout.preview_percent = m.previewHeightPercent;
      layout.preview_padding = m.previewPadding;
      layout.side_padding = m.contentSidePadding;
      layout.tab_spacing = m.tabSpacing;
      layout.underline = m.headerUnderlineSize;
      layout.full_slot = m.tabPillFullSlot;
      return;
    }
    case Operation::VectorFont:
#if CROSSPOINT_VECTOR_FONTS
      sdFontSystem.ensureLoaded(renderer, data);
#endif
      return;
    case Operation::Paint:
#if !FREEINK_BAND_ONLY
    {
      auto& draw = *static_cast<Buffered*>(data);
      const auto& c = *draw.command;
      if (c.resource == XP_UI_READER_FOOTER) {
        const auto labels = input.mapLabels(tr(STR_BACK), draw.label, tr(STR_DIR_UP), tr(STR_DIR_DOWN));
        GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
      } else if (c.resource == XP_UI_TEXT_PREVIEW) {
        const auto old = renderer.getClipRect();
        const auto clip = draw.clip;
        renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
        const auto& r = c.rect;
        renderPreview(renderer, slot->preview, draw.padding, draw.gap, Rect{r.x, r.y, r.w, r.h}, draw.label);
        renderer.setClipRect(old[0], old[1], old[2], old[3]);
      } else {
        renderer.drawUiText(c, draw.clip, draw.label);
      }
    }
#endif
      return;
  }
}

}  // namespace textsettings

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Epub/hyphenation/Hyphenator.h>
const XpParaAllocator* paragraphPhysicalAllocator();
extern GfxRenderer renderer;

// Rust lays the preview out and records it (option_popup/text_settings.rs).
extern "C" void xp_native_text_preview(void* raw, int32_t font, XpUiTextPreviewKey* key, XpUiTextSample* out) {
  static_assert(sizeof(std::unique_ptr<uint8_t[]>) == sizeof(uint8_t*));
#if UINTPTR_MAX == UINT32_MAX
  static_assert(sizeof(XpUiTextSample) == 24);
#else
  static_assert(sizeof(XpUiTextSample) == 40 && alignof(XpUiTextSample) == 8 &&
                offsetof(XpUiTextSample, language) == 32);
#endif
  auto& page = static_cast<textsettings::TextStorage*>(raw)->preview;
  *key = textsettings::Preview(font).key;
  *out = {reinterpret_cast<uint8_t**>(&page.arena),
          &page.size,
          &page.key,
          paragraphPhysicalAllocator(),
          Hyphenator::preferredLanguageId(),
          SETTINGS.lineSpacing,
          SETTINGS.sdFontFamilyName[0] != 0,
          renderer.getFontCacheManager() != nullptr};
}
#endif
