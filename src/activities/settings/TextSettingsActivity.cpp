#include "TextSettingsActivity.h"

#include <GfxRenderer.h>
#include <I18n.h>

#include "CrossPointSettings.h"
#include "SdCardFontSystem.h"
#include "TextSettingsBands.h"
#include "components/OptionPopup.h"
#include "components/RustInputSnapshot.h"
#include "components/UITheme.h"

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

constexpr uint8_t CrossPointSettings::* FIELDS[] = {
    &CrossPointSettings::lineSpacing,           &CrossPointSettings::wordSpacing,
    &CrossPointSettings::characterSpacing,      &CrossPointSettings::extraParagraphSpacing,
    &CrossPointSettings::paragraphIndentSpaces, &CrossPointSettings::paragraphAlignment,
    &CrossPointSettings::screenMargin,          &CrossPointSettings::focusReadingEnabled,
    &CrossPointSettings::hyphenationEnabled,    &CrossPointSettings::embeddedStyle,
    &CrossPointSettings::textAntiAliasing};
static_assert(std::size(FIELDS) == XP_UI_TEXT_FIELD_COUNT);
static_assert(FIELDS[XP_UI_TEXT_LINE] == &CrossPointSettings::lineSpacing);
static_assert(FIELDS[XP_UI_TEXT_WORD] == &CrossPointSettings::wordSpacing);
static_assert(FIELDS[XP_UI_TEXT_CHARACTER] == &CrossPointSettings::characterSpacing);
static_assert(FIELDS[XP_UI_TEXT_PARAGRAPH_GAP] == &CrossPointSettings::extraParagraphSpacing);
static_assert(FIELDS[XP_UI_TEXT_INDENT] == &CrossPointSettings::paragraphIndentSpaces);
static_assert(FIELDS[XP_UI_TEXT_ALIGNMENT] == &CrossPointSettings::paragraphAlignment);
static_assert(FIELDS[XP_UI_TEXT_MARGIN] == &CrossPointSettings::screenMargin);
static_assert(FIELDS[XP_UI_TEXT_FOCUS] == &CrossPointSettings::focusReadingEnabled);
static_assert(FIELDS[XP_UI_TEXT_HYPHENATION] == &CrossPointSettings::hyphenationEnabled);
static_assert(FIELDS[XP_UI_TEXT_EMBEDDED] == &CrossPointSettings::embeddedStyle);
static_assert(FIELDS[XP_UI_TEXT_ANTIALIASING] == &CrossPointSettings::textAntiAliasing);
static_assert(CrossPointSettings::WORD_SPACING_MIN == 50 && CrossPointSettings::WORD_SPACING_MAX == 200 &&
              CrossPointSettings::WORD_SPACING_STEP == 25);
static_assert(CrossPointSettings::SCREEN_MARGIN_MIN == 5 && CrossPointSettings::SCREEN_MARGIN_MAX == 40 &&
              CrossPointSettings::SCREEN_MARGIN_STEP == 5);
}  // namespace
TextSettingsActivity::TextSettingsActivity(GfxRenderer& renderer, MappedInputManager& input, const ReaderFontCatalog*,
                                           Tab initial)
    : Activity("TextSettings", renderer, input), tab(initial) {}
void TextSettingsActivity::onEnter() {
  Activity::onEnter();
  if (!xp_text_enter(&owner, static_cast<uint8_t>(tab))) return finish();
  live.store(&owner, std::memory_order_release);
}
void TextSettingsActivity::onExit() {
  xp_text_release(&owner);
  Activity::onExit();
}
void TextSettingsActivity::loop() {
  const auto input = rustInputSnapshot(mappedInput);
  if (xp_text_input(&owner, &input)) finish();
}
void TextSettingsActivity::render(RenderLock&&) { xp_text_render(live.load(std::memory_order_acquire)); }

namespace textsettings {
namespace {
enum class Operation : uint8_t { Construct, Release, Fields, Layout, Paint, VectorFont };
struct Fields {
  uint8_t* values[XP_UI_TEXT_FIELD_COUNT];
  uint8_t *builtin, *points;
  char* family;
  uint8_t* publisher;
};
static_assert(sizeof(Fields) == 15 * sizeof(void*));
static_assert(sizeof(SETTINGS.sdFontFamilyName) == 32 && CrossPointSettings::BUILTIN_FONT_COUNT == 1 &&
              CrossPointSettings::NOTOSANS == 0);
struct TextStorage {
  OptionPopup popup;
  PreviewLayout preview;
};
static_assert(sizeof(TextStorage) <= 832 && alignof(TextStorage) <= alignof(uint32_t));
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
    case Operation::Fields: {
      auto& fields = *static_cast<Fields*>(data);
      for (size_t i = 0; i < std::size(FIELDS); ++i) fields.values[i] = &(SETTINGS.*FIELDS[i]);
      fields.builtin = &SETTINGS.fontFamily;
      fields.points = &SETTINGS.fontPointSize;
      fields.family = SETTINGS.sdFontFamilyName;
#if CROSSPOINT_VECTOR_FONTS
      fields.publisher = &SETTINGS.publisherFonts;
#else
      fields.publisher = nullptr;
#endif
      return;
    }
    case Operation::Layout: {
      auto& layout = *static_cast<XpUiTextLayout*>(data);
      const auto safe = makeUiTarget(renderer).deviceContext().safeRect();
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
      sdFontSystem.ensureLoaded(renderer);
#endif
      return;
    case Operation::Paint:
#if !FREEINK_BAND_ONLY
    {
      auto& draw = *static_cast<Buffered*>(data);
      const auto& c = *draw.command;
      if (c.resource == XP_UI_READER_HEADER) {
        GUI.drawHeader(renderer, UITheme::getInstance().getHeaderRect(renderer, true, false), tr(STR_TEXT_SETTINGS));
      } else if (c.resource == XP_UI_READER_FOOTER) {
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

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
PreviewLayout& previewLayout(void* raw) { return static_cast<TextStorage*>(raw)->preview; }
#endif
}  // namespace textsettings
