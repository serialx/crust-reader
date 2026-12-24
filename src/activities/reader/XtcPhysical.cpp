#ifndef XP_APP_TEST
#include <BoardConfig.h>
#include <FsHelpers.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Xtc/RustXtcParser.h>
#include <xp_app.h>
#include <xp_epub_session.h>
#include <xp_simple_screen.h>
#include <xp_ui_boot.h>

#include <algorithm>
#include <cstddef>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/themes/BaseTheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace {
struct StatusLayout {
  int16_t width, height, top, bottom, bar;
  uint8_t mode, title;
};
// The Rust XTC page reads this record directly (xtc/page.rs, Layout).
static_assert(offsetof(StatusLayout, width) == 0 && offsetof(StatusLayout, height) == 2 &&
              offsetof(StatusLayout, top) == 4 && offsetof(StatusLayout, bottom) == 6 &&
              offsetof(StatusLayout, bar) == 8 && offsetof(StatusLayout, mode) == 10 &&
              offsetof(StatusLayout, title) == 11 && sizeof(StatusLayout) == 12);

// Like ProgressFile::Context::file.reset(), the destructor closes the file
// under the storage lock once. An explicit close before delete locks twice.
uint8_t releaseProgress(void* raw) {
  delete static_cast<HalFile*>(raw);
  return 1;
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
uint32_t identity(void* raw) { return static_cast<xtc::RustXtcParser*>(raw)->sourceIdentity(); }
#endif
bool progress(XpAppText cache, uint32_t* page) {
  HalFile file;
  const auto path = std::string(reinterpret_cast<const char*>(cache.data), cache.len) + "/progress.bin";
  uint8_t bytes[4];
  if (!Storage.openFileForRead("XTC", path, file) || file.read(bytes, 4) != 4) return false;
  *page = uint32_t(bytes[0]) | uint32_t(bytes[1]) << 8 | uint32_t(bytes[2]) << 16 | uint32_t(bytes[3]) << 24;
  return true;
}
void status(StatusLayout* layout) {
  const auto sb = SETTINGS.statusBarSpec();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  *layout = {int16_t(renderer.getScreenWidth()),
             int16_t(renderer.getScreenHeight()),
             int16_t(top),
             int16_t(bottom),
             int16_t(UITheme::getInstance().getStatusBarHeight()),
             sb.xtcMode,
             sb.titleMode};
}

void chapters(XpUiXtcLayout* out, const char** hints) {
  if (hints) {
    const auto labels = mappedInputManager.mapLabels(hints[0], hints[1], hints[2], hints[3]);
    hints[0] = labels.btn1;
    hints[1] = labels.btn2;
    hints[2] = labels.btn3;
    hints[3] = labels.btn4;
    return;
  }
  const auto& metrics = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto scale = uiScaleSpec();
  const bool touch = BoardConfig::hasTouch();
  XpUiXtcLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.list.screen = layout.screen;
  layout.list.font = scale.bodyFontId;
  layout.list.row_height = touch ? 0 : metrics.listRowHeight;
  layout.list.row_gap = metrics.listRowGap;
  layout.list.inset = metrics.listInset;
  layout.list.padding = metrics.listSidePadding;
  layout.list.scroll_width = metrics.listScrollWidth;
  layout.list.radius = metrics.listRowRadius;
  layout.list.selection = metrics.listSelectionStyle;
  layout.list.scroll_left = metrics.listScrollSide;
  layout.list.bold = metrics.listTitleBold;
  layout.title_font = UI_12_FONT_ID;
  layout.hint_font = SETTINGS.uiTheme == CrossPointSettings::CLASSIC ? UI_10_FONT_ID : SMALL_FONT_ID;
  layout.top_padding = metrics.topPadding;
  layout.header_height = metrics.headerHeight;
  layout.spacing = metrics.verticalSpacing;
  switch (static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme)) {
    case CrossPointSettings::CLASSIC:
      layout.footer_style = 0;
      break;
    case CrossPointSettings::ROUNDEDRAFF:
      layout.footer_style = 2;
      break;
    case CrossPointSettings::LYRA:
    case CrossPointSettings::LYRA_3_COVERS:
    case CrossPointSettings::COVER_GRID:
      layout.footer_style = 1;
      break;
  }
  layout.touch = touch;

  *out = layout;
}

#if !FREEINK_BAND_ONLY
bool drawPagePixels(GfxRenderer& renderer, const uint8_t* bytes, uint32_t length, uint16_t width, uint16_t height,
                    uint8_t depth, uint8_t pass) {
  const XpUiXtcDiagnostics diagnostics{&renderer, [](void* p, int32_t x, int32_t y, uint8_t black) {
                                         static_cast<GfxRenderer*>(p)->drawPixel(x, y, black);
                                       }};
  struct Context {
    const uint8_t* bytes;
    uint32_t length;
    uint16_t width, height;
    uint8_t depth, pass;
    const XpUiXtcDiagnostics* diagnostics;
    bool painted = false;
  } context{bytes, length, width, height, depth, pass, &diagnostics};
  XpUiBootLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.view = XP_UI_BOOT_XTC_PAGE;
  XpUiCommand command{};
  const XpUiBuffer buffer{&command, nullptr, 1, 0};
  XpUiScene scene{};
  // cppcheck-suppress knownConditionTrueFalse // Width callback returns int32_t, not the enclosing bool.
  const XpUiBootMetrics metrics{nullptr, [](void*, uint32_t, int32_t, uint8_t) { return int32_t{0}; }};
  const XpUiPaint paint{&context, nullptr, nullptr,
                        [](void*, uint32_t h, uint32_t g) -> uint8_t { return h == XP_UI_BOOT_XTC_PIXELS && g == 1; },
                        [](void* p, const XpGlyphTarget* target, const XpUiCommand*, XpUiRect) {
                          auto& c = *static_cast<Context*>(p);
                          c.painted = xp_ui_xtc_pixels(target, c.bytes, c.length, c.width, c.height, c.depth, c.pass,
                                                       c.diagnostics);
                        }};
  return xp_ui_boot_view(&layout, &metrics, &buffer, &scene) && renderer.drawUiScene(scene, &paint) && context.painted;
}

bool drawPageError(GfxRenderer& renderer, const char* text) {
  struct Context {
    GfxRenderer& renderer;
    const char* text;
  } context{renderer, text};
  XpUiBootLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.error_font = UI_12_FONT_ID;
  layout.line_height = renderer.getLineHeight(UI_12_FONT_ID);
  layout.view = XP_UI_BOOT_PAGE_ERROR;
  layout.refresh = XP_UI_FAST;
  XpUiCommand commands[2]{};
  const XpUiBuffer buffer{commands, nullptr, 2, 0};
  XpUiScene scene{};
  const XpUiBootMetrics metrics{&context, [](void* p, uint32_t handle, int32_t font, uint8_t style) -> int32_t {
                                  const auto& c = *static_cast<Context*>(p);
                                  return handle == XP_UI_BOOT_ERROR
                                             ? c.renderer.getTextWidth(font, c.text,
                                                                       static_cast<EpdFontFamily::Style>(style))
                                             : -1;
                                }};
  const XpUiPaint paint{&context, nullptr, nullptr,
                        [](void*, uint32_t h, uint32_t g) -> uint8_t { return h == XP_UI_BOOT_ERROR && g == 1; },
                        [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
                          const auto& c = *static_cast<Context*>(p);
                          c.renderer.drawUiText(*command, clip, c.text);
                        }};
  if (!xp_ui_boot_view(&layout, &metrics, &buffer, &scene)) return false;
  if (!renderer.drawUiScene(scene, &paint)) {
    LOG_ERR("RUI", "Cannot build XTC error scene");
    return false;
  }
  renderer.displayBuffer();
  return true;
}

bool buffered(const uint8_t* bytes, uint32_t length, uint16_t width, uint16_t height, uint8_t depth, uint8_t pass,
              const XpEpubStatus* status, const XpUiXtcOverlay* overlay) {
  if (status) {
    if (overlay->clear.h > 0)
      renderer.fillRect(overlay->clear.x, overlay->clear.y, overlay->clear.w, overlay->clear.h, false);
    GUI.drawStatusBar(renderer, status->book_progress, status->page, status->pages,
                      std::string(reinterpret_cast<const char*>(status->title.data), status->title.len),
                      overlay->padding_bottom);
    return true;
  }
  if (!bytes) return renderer.grayscaleCapabilities().base == HalDisplay::GrayscaleBase::Combined;
  return drawPagePixels(renderer, bytes, length, width, height, depth, pass);
}
bool error(const char* text) { return drawPageError(renderer, text); }

// The Rust frame starts with these two words. It lends them and the commands
// only for one call under the render lock.
struct ChapterLabels {
  const void* owner;
  const char* (*label)(const void*, uint32_t);

  const char* text(uint32_t handle) const { return label(owner, handle); }
  XpUiPaint paint();
};

XpUiPaint ChapterLabels::paint() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t handle, uint32_t generation) -> uint8_t {
            const char* value = static_cast<ChapterLabels*>(p)->text(handle);
            return generation == 1 && value && strlen(value) < XP_UI_MAX_TEXT;
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
            const auto& self = *static_cast<ChapterLabels*>(p);
            const char* value = self.text(command->resource);
            if (command->kind == XP_UI_HINT_TEXT) {
              const auto old = renderer.getClipRect();
              renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
              BaseTheme::drawHintLabel(renderer, command->font, value, command->rect.x, command->rect.w,
                                       command->rect.y, command->rect.h);
              renderer.setClipRect(old[0], old[1], old[2], old[3]);
            } else {
              renderer.drawUiText(*command, clip, value);
            }
          }};
}

bool list(const XpUiScene* scene, void* raw) {
  const auto paint = static_cast<ChapterLabels*>(raw)->paint();
  return renderer.drawUiScene(*scene, &paint);
}
#endif
struct Physical {
  decltype(&progress) readProgress;
  decltype(&releaseProgress) releaseProgressFile;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  decltype(&identity) sourceIdentity;
#endif
  decltype(&status) layout;
  decltype(&chapters) chapterLayout;
#if !FREEINK_BAND_ONLY
  decltype(&buffered) draw;
  decltype(&error) drawError;
  decltype(&list) drawList;
#endif
};
}  // namespace
extern "C" const Physical XP_XTC_PHYSICAL{
    progress, releaseProgress,
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    identity,
#endif
    status,   chapters,
#if !FREEINK_BAND_ONLY
    buffered, error,           list,
#endif
};
#endif
