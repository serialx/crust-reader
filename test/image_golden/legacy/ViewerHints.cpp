#include "ViewerHints.h"

#include <PanelDrivers.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <GfxRenderer.h>
#include <I18n.h>
#include <Memory.h>
#include <PreparedScreenText.h>

#include <algorithm>
#include <cstring>

#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
constexpr int EDGE = 8;

void drawImageHints(GfxRenderer& renderer, uint8_t flags) {
  const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), flags & 1 ? tr(STR_SET_SLEEP_COVER) : "",
                                                   flags & 2 ? "<" : "", flags & 4 ? ">" : "");
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}

// Draw the hints over the picture and keep the end of each panel row. Refuse if a hint reaches further.
bool rasterHints(const viewer::HintPage& page) {
  constexpr int bandRows = 16;
  const int panelStride = residentpanel::stride();
  auto scratch = makeUniqueNoThrow<uint8_t[]>(2 * bandRows * panelStride);
  if (!scratch) return false;
  XpPageTarget panel{};
  renderer.pageTarget(panel, false);
  auto band = panel.glyphs;
  band.buffer = scratch.get();
  band.strip = 1;
  const auto clip = renderer.getClipRect();
  std::unique_ptr<XpUiPlan, decltype(&xp_ui_plan_drop)> plan(nullptr, xp_ui_plan_drop);
  if (renderer.isSdCardFont(UI_10_FONT_ID)) {
    plan.reset(xp_ui_plan_create(band.width, band.height, 24 * 1024));
    const auto* fonts = renderer.getFontMap().raw();
    if (!plan || !xp_font_files_begin(fonts)) return false;
    {
      GfxRenderer::RecordScope record(renderer, *plan);
      renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
      drawImageHints(renderer, page.flags);
      renderer.setClipRect(clip[0], clip[1], clip[2], clip[3]);
    }
    const auto result = xp_font_screen_load_pixels(fonts, XP_PIXELS_OVER_LIST, plan.get());
    if ((result != XP_FONT_SCREEN_BOUND && result != XP_FONT_SCREEN_DEGRADED) || !xp_ui_plan_ready(plan.get()))
      return false;
  }
  for (unsigned pass = 0; pass < (page.monoOnly ? 1u : 3u); ++pass) {
    auto drawHints = [&](int first, int count) {
      GfxRenderer::PreparedPlane target(renderer, scratch.get(), first, count,
                                        static_cast<GfxRenderer::RenderMode>(pass), page.absolute && pass != 0);
      renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
      drawImageHints(renderer, page.flags);
      renderer.setClipRect(clip[0], clip[1], clip[2], clip[3]);
    };
    PreparedScreenText labels(renderer);
    // Relative gray passes clear the hint area without drawing text.
    const bool recorded = plan && (pass == 0 || page.absolute);
    if (!recorded) {
      labels.beginPreparation();
      memset(scratch.get(), 255, bandRows * panelStride);
      drawHints(0, bandRows);
      if (!labels.finishPass()) return false;
    }
    uint8_t* edge = page.edge(page.page, pass);
    if (!edge) return false;
    for (int first = 0; first < residentpanel::height(); first += bandRows) {
      const int count = std::min(bandRows, residentpanel::height() - first);
      band.originY = first;
      band.rows = count;
      band.bufferLen = count * panelStride;
      page.image(page.page, band, pass);
      auto* before = scratch.get() + bandRows * panelStride;
      memcpy(before, band.buffer, band.bufferLen);
      if (recorded) {
        band.plane = pass;
        band.absolute = page.absolute && pass != 0;
        if (!xp_ui_plan_replay(plan.get(), &band)) return false;
      } else {
        if (!labels.beginBand()) return false;
        drawHints(first, count);
        if (!labels.finishPass()) return false;
      }
      for (int r = 0; r < count; ++r) {
        const int offset = panelStride * r;
        const uint8_t* after = band.buffer + offset;
        if (memcmp(before + offset, after, panelStride - EDGE) != 0) return false;
        memcpy(edge + (first + r) * EDGE, after + panelStride - EDGE, EDGE);
      }
    }
  }
  return true;
}
}  // namespace

bool viewer::captureHints(const HintPage& page) {
  const auto* fonts = renderer.getFontMap().raw();
  if (renderer.isSdCardFont(UI_10_FONT_ID)) return rasterHints(page);
  if (!xp_font_screen_pin_resident(fonts)) return false;
  const bool captured = rasterHints(page);
  return xp_font_screen_end(fonts) && captured;
}
#endif
