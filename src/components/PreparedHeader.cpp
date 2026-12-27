#include "PreparedHeader.h"

#include <cstdio>

#include "HeaderPaint.h"
#if XP_UI_PREPARED_TEXT
#include <PreparedGfxTarget.h>
#endif

#include "UIScale.h"
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && XP_FBF_COMPARE) || defined(XP_HOME_BAND_TEST)
#include "RecordingUiTarget.h"
#include "UiPlanMetrics.h"
#endif

#if !(FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && FREEINK_BAND_ONLY) || XP_FBF_COMPARE || \
    defined(XP_APP_TEST) || defined(XP_HOME_BAND_TEST)
namespace fui = freeink::ui;

void PreparedHeader::capture(const GfxRenderer& renderer, Rect rect, const char* title, const char* subtitle,
                             bool backButton, const HeaderSample* sample) {
  const auto fonts = uiScaleSpec();
  fui::GfxRendererTarget target(renderer);
  // Compact headers measure clock and title ink before the first strip is painted.
  target.setFont(fui::GfxRendererTarget::FONT_SMALL, SMALL_FONT_ID);
  target.setFont(fui::GfxRendererTarget::FONT_BODY, fonts.bodyFontId);
  target.setFont(fui::GfxRendererTarget::FONT_TITLE, fonts.titleFontId);
  target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  band = BaseTheme::prepareHeader(renderer, rect, title, subtitle, backButton, target, props, sample);
  if (props.status.battery.label) {
    snprintf(percentage, sizeof(percentage), "%s", props.status.battery.label);
    props.status.battery.label = percentage;
  }
  if (props.status.clockText) {
    snprintf(clock, sizeof(clock), "%s", props.status.clockText);
    props.status.clockText = clock;
  }
}

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && XP_FBF_COMPARE) || defined(XP_HOME_BAND_TEST)
namespace {
// The SDK supplies the final title width after clock and battery reservations.
class HomeHeaderTarget final : public RecordingUiTarget {
  const GfxRenderer& gfx;
  const char* title;
  XpUiCommand* saved;

 public:
  HomeHeaderTarget(fui::GfxRendererTarget& target, const GfxRenderer& gfx, const char* title, XpUiCommand* cut)
      : RecordingUiTarget(target, gfx), gfx(gfx), title(title), saved(cut) {}
  void bitmap(fui::Rect r, fui::BitmapRef b, fui::BitmapMode mode, fui::Paint foreground,
              fui::Rotation rotation) override {
    native().bitmap(r, b, mode, foreground, rotation);
  }
  void text(fui::Rect r, const char* value, fui::TextStyle style) override {
    if (!title || value != title || style.font != fui::GfxRendererTarget::FONT_TITLE ||
        style.rotation != fui::Rotation::None || style.maxLines > 1 || r.empty())
      return RecordingUiTarget::text(r, value, style);
    const int font = uiScaleSpec().titleFontId;
    const auto face = style.bold ? EpdFontFamily::BOLD : EpdFontFamily::REGULAR;
    if (!saved) {
      const auto line = UiPlanMetrics::fitTitle(gfx, font, value, r.width, face);
      return RecordingUiTarget::text(r, line ? line.get() : value, style);
    }
    auto& cut = *saved;
    const size_t n = cut.text_len;
    cut.max_lines = 0;
    cut.align = 0;
    cut.resource = 0;
    cut.text_len = 0;
    if (n && n < strlen(value) && cut.text_start == r.width && cut.font == font && cut.style == face &&
        cut.generation == fontTableGeneration.load(std::memory_order_acquire)) {
      std::string line(value, n);
      line += "…";
      cut.text_len = n;
      return RecordingUiTarget::text(r, line.c_str(), style);
    }
    const auto line = gfx.truncatedText(font, value, r.width, face);
    if (line.size() > 3 && line.size() <= UINT16_MAX && line.compare(line.size() - 3, 3, "…") == 0 &&
        line.size() - 3 < strlen(value) && !memcmp(value, line.data(), line.size() - 3) && line != value) {
      cut.font = font;
      cut.style = face;
      cut.text_start = r.width;
      cut.text_len = line.size() - 3;
    }
    RecordingUiTarget::text(r, line.c_str(), style);
  }
};
}  // namespace
#endif

// Each path keeps only its own targets on the stack while the header draws.
#if XP_UI_PREPARED_TEXT
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && XP_FBF_COMPARE) || defined(XP_HOME_BAND_TEST)
// cppcheck-suppress constParameterPointer // HomeHeaderTarget::text writes the fitted title through this command.
[[gnu::noinline]] static void paintRecorded(const GfxRenderer& renderer, XpUiCommand* cut, fui::Rect band,
                                            const fui::HeaderProps& props) {
  const auto fonts = uiScaleSpec();
  fui::GfxRendererTarget native(renderer);
  native.setFont(fui::GfxRendererTarget::FONT_SMALL, SMALL_FONT_ID);
  native.setFont(fui::GfxRendererTarget::FONT_BODY, fonts.bodyFontId);
  native.setFont(fui::GfxRendererTarget::FONT_TITLE, fonts.titleFontId);
  native.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  HomeHeaderTarget header(native, renderer, props.title, cut);
  header_paint::paint(header, band, props);
}
#endif

[[gnu::noinline]] static void paintPrepared(const GfxRenderer& renderer, fui::Rect band,
                                            const fui::HeaderProps& props) {
  const auto fonts = uiScaleSpec();
  PreparedGfxTarget target(renderer, SMALL_FONT_ID, fonts.bodyFontId, fonts.titleFontId, SMALL_FONT_ID);
  header_paint::paint(target.targetForPass(), band, props);
}
#endif

// The comparison frame and its host reference retain their own recorded text path.
void PreparedHeader::paint(const GfxRenderer& renderer, [[maybe_unused]] XpUiCommand* cut) const {
#if XP_UI_PREPARED_TEXT
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && XP_FBF_COMPARE) || defined(XP_HOME_BAND_TEST)
  if (cut || (props.title && renderer.recordingPlan() && renderer.isSdCardFont(uiScaleSpec().titleFontId))) {
    return paintRecorded(renderer, cut, band, props);
  }
#endif
  paintPrepared(renderer, band, props);
#else
  const auto fonts = uiScaleSpec();
  fui::GfxRendererTarget target(renderer);
  target.setFont(fui::GfxRendererTarget::FONT_SMALL, SMALL_FONT_ID);
  target.setFont(fui::GfxRendererTarget::FONT_BODY, fonts.bodyFontId);
  target.setFont(fui::GfxRendererTarget::FONT_TITLE, fonts.titleFontId);
  target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  header_paint::paint(target, band, props);
#endif
}
#endif
