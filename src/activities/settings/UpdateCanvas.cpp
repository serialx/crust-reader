#include "UpdateCanvas.h"

#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <esp_rom_crc.h>

#include <numeric>

#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace fui = freeink::ui;
// cppcheck-suppress uninitMemberVar // Rust updates::make writes Content::new into the prefix before use.
UpdateCanvas::UpdateCanvas(const char* title, GfxRenderer& r, MappedInputManager& input)
    : name(title), renderer(r), mappedInput(input) {}

UpdateCanvas::~UpdateCanvas() = default;

// Plain measurements shared by recorded and buffered update scenes.
// Keep in step with updates/progress.rs. The renderer owns all metric sources.
struct UpdateProgress {
  XpUiRect bar;
  int32_t lineHeight, spacing;
  int16_t width, height;
  uint8_t kind;
  bool found, a4;
};
static_assert(sizeof(UpdateProgress) == 24);
static_assert(BaseTheme::PROGRESS_LABEL_GAP == 15);

static UpdateProgress progressMetrics(uint8_t kind, const XpUiRect* bar, int lineHeight) {
  UpdateProgress result{};
#if FREEINK_DEVICE_EEGO_A4
  result.a4 = true;
#endif
  if (bar) {
    result.bar = *bar;
    result.lineHeight = lineHeight;
    result.spacing = UITheme::getInstance().getMetrics().verticalSpacing;
    result.height = renderer.getScreenHeight();
    result.width = renderer.getScreenWidth();
    result.kind = kind;
    result.found = true;
  }
  return result;
}
void UpdateCanvas::forget() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  auto* source = renderer.presentationSource();
  if (source && source->owner == this) renderer.forgetPresentation(source);
#endif
}
bool UpdateCanvas::reserve(uint16_t count) {
  if (count <= capacity) return true;
  if (count > 128) return false;
  auto replacement = makeUniqueNoThrow<XpUiCommand[]>(count);
  if (!replacement) {
    LOG_ERR("RUI", "Cannot allocate %u update command bytes", unsigned(count * sizeof(XpUiCommand)));
    return false;
  }
  commands = std::move(replacement);
  capacity = count;
  return true;
}
// Standard CRC32 matching zlib/Python zlib.crc32().
bool UpdateCanvas::computeFileCrc32(const char* path, uint32_t& outCrc) {
  HalFile f;
  if (!Storage.openFileForRead("FONT", path, f)) {
    return false;
  }
  constexpr size_t BUF_SIZE = 128;
  uint8_t buf[BUF_SIZE];
  uint32_t crc = 0;
  while (f.available()) {
    const int n = f.read(buf, BUF_SIZE);
    if (n <= 0) break;
    crc = esp_rom_crc32_le(crc, buf, static_cast<uint32_t>(n));
  }
  outCrc = crc;
  return true;
}

extern "C" {
UpdateCanvas* xp_update_canvas(const char* name, size_t bytes) {
  if (bytes > sizeof(UpdateCanvas::content)) return nullptr;
  auto c = makeUniqueNoThrow<UpdateCanvas>(name, renderer, mappedInputManager);
  if (c && static_cast<void*>(c.get()) != c->content) return nullptr;
  return c.release();
}
void xp_update_release(UpdateCanvas* c, bool final) {
  if (final)
    delete c;
  else
    vSemaphoreDelete(c->resourceMutex);
}
void xp_update_lock(UpdateCanvas* c) { xSemaphoreTakeRecursive(c->resourceMutex, portMAX_DELAY); }
void xp_update_unlock(UpdateCanvas* c) { xSemaphoreGiveRecursive(c->resourceMutex); }
void xp_update_detach(UpdateCanvas* c) {
  c->forget();
  c->commands.reset();
  c->capacity = 0;
}
bool xp_update_bands() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  return display.usesBandPath();
#else
  return false;
#endif
}
XpUiUpdateFeedback* xp_update_layout(UpdateCanvas* c, bool confirm, XpUiUpdateLayout* out, const char** versions,
                                     uint32_t* counts) {
  c->forget();
  ::new (&c->next) XpUiUpdateFeedback;
  versions[0] = CROSSPOINT_VERSION;
  versions[1] = !confirm ? "" : c->latest ? c->latest : c->updater.getLatestVersion().c_str();
  counts[0] = c->clearedCount;
  counts[1] = c->failedCount;
  auto& layout = *out;
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  auto& l = layout.list;
  auto& style = l.list;
  style.screen = {0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
  style.area = {int16_t(left), int16_t(top), int16_t(renderer.getScreenWidth() - left - right),
                int16_t(renderer.getScreenHeight() - top - bottom)};
  style.font = fonts.bodyFontId;
  style.row_height = m.listRowHeight;
  style.scroll_width = m.listScrollWidth;
  style.scroll_left = m.listScrollSide;
  l.small_font = fonts.smallFontId;
  l.top_padding = m.topPadding;
  l.header_height = m.headerHeight;
  l.hints_height = m.buttonHintsHeight;
  l.spacing = m.verticalSpacing;
  l.side_padding = m.contentSidePadding;
  l.touch = c->mappedInput.hasTouch();
  layout.progress_height = m.progressBarHeight;
  layout.popup_padding = m.optionPopupInnerPadding;
  layout.popup_gap = m.optionPopupItemSpacing;
  layout.popup_side_margin = m.optionPopupDialogSideMargin;
  layout.selection_padding = m.optionPopupSelectionVPadding;
  layout.popup_radius = m.popupCornerRadius;
  layout.popup_border = m.popupFrameThickness;
  return &c->next;
}
bool xp_update_reserve(UpdateCanvas* c, uint16_t n, XpUiBuffer* out) {
  if (!c->reserve(n)) return false;
  *out = {c->commands.get(), nullptr, c->capacity, 0};
  return true;
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
// The record of the shown picture and the commands behind it. A replay gets them only while
// that record is the source of the screen, with the temporary text of the fonts.
void* xp_update_loan(UpdateCanvas* c, XpUiBuffer* bank, bool replay) {
  void* record = c->completed.record;
  if (replay) {
    if (c->renderer.presentationSource() != record) return nullptr;
  }
  *bank = {c->commands.get(), nullptr, c->capacity, 0};
  return record;
}
UpdateProgress xp_update_progress(uint8_t kind, const XpUiRect* bar, int32_t lineHeight) {
  return progressMetrics(kind, bar, lineHeight);
}
#endif
#if !FREEINK_BAND_ONLY
UpdateProgress xp_update_region(uint8_t kind, const XpUiRect* bar) {
  return progressMetrics(kind, bar, renderer.getLineHeight(UI_10_FONT_ID));
}
struct UpdateLoan {
  UpdateCanvas& canvas;
  const char* const* labels;
  const XpUiSettingsRow* rows;
  size_t count;
  const char* text(uint32_t h) const {
    if (h >= 0x40000000) return h <= 0x4000001d ? labels[6 + h - 0x40000000] : "";
    if (!h) return "";
    const auto i = uint16_t((h - 1) / 4);
    if (i >= count) return nullptr;
    const auto& r = rows[i];
    switch ((h - 1) % 4) {
      case 0:
        return r.label;
      case 1:
        return r.subtitle;
      case 2:
        return r.value;
      default:
        return nullptr;
    }
  }
  XpUiPaint resources() {
    return {this, nullptr, nullptr,
            [](void* p, uint32_t h, uint32_t g) -> uint8_t {
              return g == 1 && (h == 0x80000001 || h == 0x80000002 || h == 0x80000003 ||
                                static_cast<UpdateLoan*>(p)->text(h) != nullptr);
            },
            [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
              const auto& self = *static_cast<UpdateLoan*>(p);
              const auto r = c->rect;
              if (c->resource == 0x80000001) {
                BaseTheme::drawHeader(self.canvas.renderer, Rect{r.x, r.y, r.w, r.h}, self.labels[0], self.labels[1]);
              } else if (c->resource == 0x80000002) {
                const auto h =
                    self.canvas.mappedInput.mapLabels(self.labels[2], self.labels[3], self.labels[4], self.labels[5]);
                GUI.drawButtonHints(self.canvas.renderer, h.btn1, h.btn2, h.btn3, h.btn4);
              } else if (c->resource == 0x80000003)
                LOG_DBG("UI", "Drawing progress bar: current=%u, total=%u, percent=%d", unsigned(c->font), 100,
                        unsigned(c->font));
              else
                self.canvas.renderer.drawUiText(*c, clip, self.text(c->resource));
            }};
  }
};
static bool drawProgressWindow(XpUiScene scene, const XpUiPaint& paint, XpUiRect region) {
  if (!region.h) return renderer.drawUiScene(scene, &paint);
  // Clear bypasses clipping, so replace the full-plane clear with a bounded fill.
  if (scene.command_count && scene.commands[0].kind == XP_UI_CLEAR) {
    ++scene.commands;
    --scene.command_count;
  }
  const auto saved = renderer.getClipRect();
  renderer.setClipRect(region.x, region.y, region.w, region.h);
  renderer.fillRect(region.x, region.y, region.w, region.h, false);
  const bool ok = renderer.drawUiScene(scene, &paint);
  renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
  return ok;
}

uint8_t xp_update_buffered(UpdateCanvas* c, const XpUiScene* view, XpUiRect region, const char* const* labels,
                           const XpUiSettingsRow* rows, size_t count) {
  const auto& scene = *view;
  UpdateLoan loan{*c, labels, rows, count};
  const auto paint = loan.resources();
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath() || !drawProgressWindow(scene, paint, region))
#else
  if (!drawProgressWindow(scene, paint, region))
#endif

    return 0;
  return 1;
}
#endif
}
