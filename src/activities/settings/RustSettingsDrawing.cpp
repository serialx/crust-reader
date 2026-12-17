#include <FreeInkUIGfxRenderer.h>
#include <xp_settings_shell.h>

#include "activities/ActivityManager.h"
#include "activities/reader/RustReaderDrawing.h"
#include "components/RecordingUiTarget.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

void xp_settings_shell_metrics(XpUiUtilityFacts* facts, XpUiSettingsLayout* layout) {
  const auto& renderer = activityManager.renderer;
  sampleUtilityFacts(renderer, activityManager.mappedInput, *facts);
  const auto& m = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  *layout = {};
  layout->list.row_height = m.listRowHeight;
  layout->list.row_gap = m.listRowGap;
  layout->list.inset = m.listInset;
  layout->list.padding = m.listSidePadding;
  layout->list.scroll_width = m.listScrollWidth;
  layout->list.scroll_left = m.listScrollSide;
  layout->safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                  static_cast<int16_t>(safe.height)};
  layout->fixed_font = UI_12_FONT_ID;
  layout->help_font = UI_10_FONT_ID;
  layout->tab_height = m.tabBarHeight;
  layout->preview_height = UITheme::getInstance().getStatusBarHeight();
  layout->side_padding = m.contentSidePadding;
}

namespace {
// Keep the icon target off the buffered header's render stack.
[[gnu::noinline]] void drawSettingsIcon(const GfxRenderer& renderer, const XpUiCommand& command, XpUiRect clip,
                                        uint8_t icon) {
  static constexpr const freeink::Icon* icons[] = {&icon_settings_32, &icon_smartphone_32, &icon_book_open_32,
                                                   &icon_pointer_32,  &icon_library_32,    &icon_wifi_32};
  if (icon > 6) return;
  const auto r = command.rect;
  const auto old = renderer.getClipRect();
  renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  auto target = makeUiTarget(renderer);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  RecordingUiTarget recording(target, renderer);
  freeink::ui::DrawTarget& sink = renderer.recordingPlan() ? static_cast<freeink::ui::DrawTarget&>(recording) : target;
#else
  auto& sink = target;
#endif
  sink.bitmap({r.x, r.y, r.w, r.h}, freeink::ui::bitmapFromIcon(*icons[icon - 1]), freeink::ui::BitmapMode::Contain,
              freeink::ui::Paint::solid(command.paint == 1 ? freeink::ui::Color::White : freeink::ui::Color::Black),
              freeink::ui::Rotation::None);
  renderer.setClipRect(old[0], old[1], old[2], old[3]);
}
}  // namespace

void xp_settings_shell_paint(const XpUiCommand* command, XpUiRect clip, const char* title, uint8_t icon) {
  const auto& renderer = activityManager.renderer;
  if (icon == 0) {
    const auto r = command->rect;
    GUI.drawHeader(renderer, Rect{r.x, r.y, r.w, r.h}, title, CROSSPOINT_VERSION);
    return;
  }
  drawSettingsIcon(renderer, *command, clip, icon);
}

void xp_settings_shell_theme_reload(void) { UITheme::getInstance().reload(); }
