// The leaves of a Rust list that need the native renderer or the theme. The Rust side is
// app/scene/list/leaves.rs. The caller holds the render lock and keeps all operands alive.
#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FreeInkUIIcon.h>
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <Memory.h>

#include "CrossPointSettings.h"
#include "HeaderBackTapTarget.h"
#include "MappedInputManager.h"
#include "UITheme.h"
#include "UiAppHelpers.h"
#include "icons/headerIcons.h"
#include "icons/listIcons.h"
#include "icons/search32.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct ListScope {
  GfxRenderer::RecordScope record;
  std::array<int, 4> clip;
};
static_assert(sizeof(ListScope) <= 8 * sizeof(uintptr_t) && alignof(ListScope) <= alignof(uintptr_t));

}  // namespace

// Sample the battery and the clock of a header.
extern "C" void xp_native_list_status(HeaderSample* out) {
  auto& sample = *out;
  sample = {};
  sample.percentage = powerManager.getBatteryPercentage();
  sample.charging = gpio.isUsbConnected();
  if (SETTINGS.clockShowInHeader && halClock.isAvailable())
    halClock.formatTime(sample.clock, sizeof(sample.clock), SETTINGS.clockFormat == 1);
}

// Renderer calls go into `plan`, inside `clip` if there is one, until the end of the scope.
extern "C" void xp_native_list_scope_begin(uintptr_t storage[8], XpUiPlan* plan, const XpUiRect* clip) {
  new (storage) ListScope{{renderer, *plan}, renderer.getClipRect()};
  if (clip) renderer.setClipRect(clip->x, clip->y, clip->w, clip->h);
}

extern "C" void xp_native_list_scope_end(void* storage) {
  auto& scope = *static_cast<ListScope*>(storage);
  renderer.setClipRect(scope.clip[0], scope.clip[1], scope.clip[2], scope.clip[3]);
  scope.~ListScope();
}

// The font and panel owner supplies facts only for the duration of recording.
// The caller owns the measured values and the screen clip.
struct HeaderMeasures {
  XpUiRect rect;
  int32_t titleFont, labelFont;
  uint32_t generation;
  int16_t left, right, corner, offset, drop, line;
  XpUiRect titleInk, clockInk, percentInk;
  int16_t trailingWidth, labelLine;
  XpUiRect screen;
  int16_t minTouch;
  uint8_t orientation;
  bool showPercent, touch, clockEnabled, twelveHour;
};

// UI_12 supplies both body and title. Rust measured it on the locked target.
extern "C" bool xp_native_header_facts(HeaderMeasures* measures, bool themeRect) {
  namespace fui = freeink::ui;
  auto& out = *measures;
  static_assert(UI_12_FONT_ID == 1831230762);
  const auto& tokens = refreshSharedUiThemeTokens(out.line);
  if (themeRect) {
    const auto r = UITheme::getInstance().getHeaderRect(renderer, true, false);
    out.rect = {int16_t(r.x), int16_t(r.y), int16_t(r.width), int16_t(r.height)};
  }
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  out.left = left;
  out.right = right;
  out.corner = BoardConfig::ACTIVE.cornerRadius;
  out.offset = BoardConfig::ACTIVE.headerOffsetY;

  out.labelFont = SMALL_FONT_ID;
  out.generation = fontTableGeneration.load(std::memory_order_acquire);
  out.screen = {0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
  out.orientation = static_cast<uint8_t>(renderer.getOrientation());
  out.minTouch = tokens.minTouchSize;
  out.touch = gpio.hasTouch();
  out.showPercent = SETTINGS.hideBatteryPercentage != CrossPointSettings::HIDE_BATTERY_PERCENTAGE::HIDE_ALWAYS;
  return out.rect.h < tokens.headerHeight && tokens.headerTitleAlign == fui::TextAlign::Left;
}

extern "C" void xp_native_header_clock(HeaderMeasures* out) {
  out->clockEnabled = SETTINGS.clockShowInHeader && halClock.isAvailable();
  out->twelveHour = SETTINGS.clockFormat == 1;
}

extern "C" void xp_native_header_clip(XpUiRect clip) { renderer.setClipRect(clip.x, clip.y, clip.w, clip.h); }

// The definition publishes Back during preparation, before the detached label passes.
extern "C" void xp_native_header_hit(XpUiRect back) {
  if (back.w) {
    HeaderBackTapTarget::set(back.x, back.y, back.w, back.h);
  } else {
    HeaderBackTapTarget::clear();
  }
}

// The existing renderer owns the icon assets and the physical Back target.
extern "C" void xp_native_header_actions(XpUiRect back, XpUiRect search, XpUiRect refresh, bool library,
                                         [[maybe_unused]] bool record) {
  namespace fui = freeink::ui;
  const auto draw = [&](XpUiRect button, const fui::BitmapRef& icon) {
    const auto area = fui::centeredRect({button.x, button.y, button.w, button.h}, {32, 32});
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (record) {
      const XpPlanImage image{icon.data,
                              {area.x, area.y, area.width, area.height},
                              icon.width,
                              icon.height,
                              static_cast<uint8_t>(fui::BitmapMode::Center),
                              0,
                              uint8_t(icon.format == fui::BitmapFormat::Mask1)};
      if (renderer.recordUiImage(image)) return;
    }
#endif
    fui::forEachBitmapPixel(
        area, icon, fui::BitmapMode::Center, [](int16_t x, int16_t y) { renderer.drawPixel(x, y, true); },
        fui::Rotation::None);
  };
  if (!library) xp_native_header_hit(back);
  if (back.w) draw(back, fui::bitmapFromIcon(icon_header_back_32));
  if (search.w) draw(search, fui::bitmapFromIcon(icon_search_32));
  if (refresh.w) draw(refresh, fui::bitmapFromIcon(icon_refresh_cw_32));
}

// The render lock pins both values for this recording.
extern "C" uint8_t xp_native_list_style(int16_t* width) {
  *width = static_cast<int16_t>(renderer.getScreenWidth());
  return GUI.homeThemeKind();
}

// Put back, confirm, previous and next into the order of the buttons.
extern "C" void xp_native_list_map_labels(const char* labels[4]) {
  const auto mapped = mappedInputManager.mapLabels(labels[0], labels[1], labels[2], labels[3]);
  labels[0] = mapped.btn1;
  labels[1] = mapped.btn2;
  labels[2] = mapped.btn3;
  labels[3] = mapped.btn4;
}
#endif
