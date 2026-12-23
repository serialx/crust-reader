#include "DefinitionBand.h"

#include <BoardConfig.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
#include <FreeInkUIGfxRenderer.h>
#include <GfxRenderer.h>
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <Memory.h>
#include <PreparedGfxTarget.h>

#include "CrossPointSettings.h"
#include "DefinitionPayload.h"
#include "components/HeaderPaint.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;
namespace fui = freeink::ui;
struct DefinitionBand {
  fui::HeaderProps props{};
  fui::Rect band{};
  fui::BatteryIndicatorProps icon{};
  std::unique_ptr<Page> plain;
  std::unique_ptr<char[]> headword;
  char counter[16]{};
  bool clock, twelveHour;
};

// Rust owns the stack storage for this synchronous decoration traversal.
extern "C" void xp_native_dictionary_record_begin(uintptr_t storage[4], XpUiPlan* plan) {
  static_assert(sizeof(GfxRenderer::RecordScope) <= 4 * sizeof(uintptr_t));
  static_assert(alignof(GfxRenderer::RecordScope) <= alignof(uintptr_t));
  new (storage) GfxRenderer::RecordScope(renderer, *plan);
}
extern "C" void xp_native_dictionary_record_end(void* storage) {
  static_cast<GfxRenderer::RecordScope*>(storage)->~RecordScope();
}
extern "C" XpUiPlan* xp_native_dictionary_recording() { return renderer.currentPlan(); }

extern "C" PreparedScreenText* xp_native_dictionary_labels_prepare() {
  auto labels = makeUniqueNoThrow<PreparedScreenText>(renderer);
  if (labels) labels->beginPreparation();
  return labels.release();
}

extern "C" bool xp_native_dictionary_labels_next(PreparedScreenText* labels) {
  return labels->finishPass() && labels->beginBand();
}

extern "C" bool xp_native_dictionary_labels_finish(PreparedScreenText* labels) {
  const bool complete = labels->finishPass();
  delete labels;
  return complete;
}

extern "C" DefinitionBand* xp_native_definition_band_prepare(const XpDefinitionPayloadStorage* storage, XpUiRect rect,
                                                             int32_t page, int32_t pages, int32_t font,
                                                             DefinitionBandHeader* style, XpAppText* body) {
  const auto& payload = DefinitionPayload::get(storage);
  const auto& slot = payload.slots[0];
  if (page < 0 || page >= slot.totalPages()) return nullptr;
  auto frame = makeUniqueNoThrow<DefinitionBand>();
  if (!frame) return nullptr;
  const Page* source;
  if (slot.pages.empty()) {
    frame->plain = payload.bandPlainPage(renderer, font, page);
    source = frame->plain.get();
  } else {
    source = slot.pages[page].get();
  }
  if (!source) return nullptr;
  const auto bytes = source->sourceBytes();
  *body = {bytes.data(), bytes.size()};

  auto& props = frame->props;
  if (pages > 1) snprintf(frame->counter, sizeof(frame->counter), "%d/%d", int(page + 1), int(pages));
  fui::GfxRendererTarget target(renderer);
  target.setFont(fui::GfxRendererTarget::FONT_BODY, uiScaleSpec().bodyFontId);
  const HeaderSample synthetic{};
  frame->band = BaseTheme::prepareHeader(renderer, Rect{rect.x, rect.y, rect.w, rect.h}, slot.headword.c_str(),
                                         pages > 1 ? frame->counter : nullptr, true, target, props, &synthetic);
  const auto& status = props.status;
  const auto& band = frame->band;
  const int line = renderer.getLineHeight(uiScaleSpec().titleFontId);
  // A shared title row can truncate at different widths for different sensor values.
  if ((band.height - line) / 2 + props.titleOffsetY < status.stripHeight) return nullptr;
  frame->clock =
      UITheme::getInstance().getMetrics().headerShowsClock && SETTINGS.clockShowInHeader && halClock.isAvailable();
  frame->twelveHour = SETTINGS.clockFormat == 1;
  *style = {{band.x, band.y, band.width, band.height},
            status.edgeInset,
            status.stripHeight,
            status.battery.glyphWidth,
            status.battery.glyphHeight,
            status.battery.gap,
            status.batteryLeft,
            status.clockCentered,
            status.battery.label != nullptr,
            SMALL_FONT_ID};
  frame->icon = status.battery;
  frame->icon.label = nullptr;
  props.status.showBattery = false;
  props.status.clockText = nullptr;
  return frame.release();
}

extern "C" void xp_native_definition_band_title(const DefinitionBand* frame) {
  const auto fonts = uiScaleSpec();
  PreparedGfxTarget target(renderer, SMALL_FONT_ID, fonts.bodyFontId, fonts.titleFontId, SMALL_FONT_ID);
  // prepareHeader() fills the same properties as for a list header. The band has no hit rects.
  header_paint::paint(target.targetForPass(), frame->band, frame->props);
}

extern "C" void xp_native_definition_band_sample(const DefinitionBand* frame, uint16_t* percent, bool* charging,
                                                 char clock[10]) {
  *percent = powerManager.getBatteryPercentage();
  *charging = gpio.isUsbConnected();
  if (frame->clock && !halClock.formatTime(clock, 10, frame->twelveHour)) clock[0] = 0;
}

extern "C" void xp_native_definition_band_battery(const DefinitionBand* frame, int16_t x, uint16_t percent,
                                                  bool charging) {
  auto icon = frame->icon;
  icon.percent = static_cast<uint8_t>(std::min<uint16_t>(100, percent));
  icon.charging = charging;
  fui::GfxRendererFrame<1> ui(renderer);
  fui::batteryIndicator(
      ui.frame, {x, frame->band.y, static_cast<int16_t>(icon.glyphWidth + 2), frame->props.status.stripHeight}, icon);
}
extern "C" bool xp_native_definition_band_own_title(DefinitionBand* frame) {
  const auto length = strlen(frame->props.title) + 1;
  frame->headword = makeUniqueNoThrow<char[]>(length);
  if (!frame->headword) return false;
  memcpy(frame->headword.get(), frame->props.title, length);
  frame->props.title = frame->headword.get();
  return true;
}

extern "C" void xp_native_definition_band_drop(DefinitionBand* frame) { delete frame; }
#endif
