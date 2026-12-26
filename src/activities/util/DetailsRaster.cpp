#include <Epub/converters/ImageDecoderFactory.h>
#include <GfxRenderer.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_app.h>
#include <xp_page_paint.h>

#include "DetailsSurface.h"
#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "util/DictHtmlPages.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace {
bool coverTaken = false;

// Only SDK raster resources live here. Label bytes, command storage and the last X3
// receipt belong to the Rust page.
struct Surface {
  HtmlPages pages;
  std::string cover;
  bool temporary;
  void* loan = nullptr;
#if !FREEINK_BAND_ONLY
  const char* labels[12]{};
  const char* text(uint32_t h) const {
    if (h == 1 || h == 2) return labels[h - 1];
    return h >= 16 && h <= 25 ? labels[h - 14] : nullptr;
  }
  void draw(const XpUiCommand& c);
  XpUiPaint resources();
#endif
};
#if !FREEINK_BAND_ONLY
enum Resource : uint32_t { Header = 1000, Footer, Cover, Html };

void Surface::draw(const XpUiCommand& c) {
  const Rect r{c.rect.x, c.rect.y, c.rect.w, c.rect.h};
  switch (c.resource) {
    case Header:
      GUI.drawHeader(renderer, r, labels[1], nullptr);
      break;
    case Footer: {
      auto hints = mappedInputManager.mapLabels(tr(STR_BACK), labels[10], "", *labels[9] ? tr(STR_DETAILS) : "");
      GUI.drawButtonHints(renderer, hints.btn1, hints.btn2, hints.btn3, hints.btn4);
      break;
    }
    case Cover:
      if (cover.empty())
        GUI.drawCoverPlaceholder(renderer, r);
      else if (auto* decoder = ImageDecoderFactory::getDecoder(cover)) {
        RenderConfig cfg{r.x, r.y, r.width, r.height};
        decoder->decodeToFramebuffer(cover, renderer, cfg);
      }
      break;
    case Html:
      if (!pages.empty()) {
        const auto body = pages[0]->sourceBytes();
        xp_details_paint(body.data(), body.size(), c.rect, 0, nullptr);
      }
      break;

    default:
      renderer.drawUiText(
          c, {0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          text(c.resource));
  }
}
XpUiPaint Surface::resources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t h, uint32_t g) -> uint8_t {
            return g == 1 && ((h >= Header && h <= Html) || static_cast<Surface*>(p)->text(h));
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
            auto& self = *static_cast<Surface*>(p);
            const auto old = renderer.getClipRect();
            // Button hints draw in portrait coordinates even over a rotated reader.
            if (c->resource == Footer) {
              const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
              switch (renderer.getOrientation()) {
                case GfxRenderer::Portrait:
                  break;
                case GfxRenderer::LandscapeClockwise:
                  clip = {clip.y, static_cast<int16_t>(w - clip.x - clip.w), clip.h, clip.w};
                  break;
                case GfxRenderer::PortraitInverted:
                  clip = {static_cast<int16_t>(w - clip.x - clip.w), static_cast<int16_t>(h - clip.y - clip.h), clip.w,
                          clip.h};
                  break;
                case GfxRenderer::LandscapeCounterClockwise:
                  clip = {static_cast<int16_t>(h - clip.y - clip.h), clip.x, clip.h, clip.w};
                  break;
              }
            }
            renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
            self.draw(*c);
            renderer.setClipRect(old[0], old[1], old[2], old[3]);
          }};
}
#endif
}  // namespace
bool takeDetailsCover() { return coverTaken; }
extern "C" void* xp_native_details_surface(XpAppText path, bool temporary) {
  auto s = makeUniqueNoThrow<Surface>();
  if (!s) {
    LOG_ERR("DETAILS", "OOM: display resources (%zu bytes)", sizeof(Surface));
    return nullptr;
  }
  if (path.len) s->cover.assign(reinterpret_cast<const char*>(path.data), path.len);
  s->temporary = temporary && !s->cover.empty();
  if (temporary) coverTaken = false;
  return s.release();
}
extern "C" void* xp_native_details_pages(void* raw) {
  auto& pages = static_cast<Surface*>(raw)->pages;
  pages.clear();
  return &pages;
}
extern "C" void xp_native_details_first(void* raw) { static_cast<Surface*>(raw)->pages.resize(1); }
#if !FREEINK_BAND_ONLY
extern "C" bool xp_native_details_buffered(void* raw, const XpUiScene* scene, const char* const* labels) {
  auto& s = *static_cast<Surface*>(raw);
  memcpy(s.labels, labels, sizeof(s.labels));
  auto paint = s.resources();
  return renderer.drawUiScene(*scene, &paint);
}
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern "C" void xp_native_details_operands(void* raw, const char** cover, XpAppText* page) {
  const auto& s = *static_cast<Surface*>(raw);
  *cover = s.cover.c_str();
  if (s.pages.empty()) return;
  const auto body = s.pages[0]->sourceBytes();
  *page = {body.data(), body.size()};
}

extern "C" int xp_native_details_bounds(const XpUiRect* rect, int bounds[4]) {
  if (!renderer.physicalBounds(*rect, bounds[0], bounds[1], bounds[2], bounds[3])) return 0;
  return renderer.getDisplayWidthBytes();
}

// The ditherer needs absolute panel coordinates even for a small crop.
extern "C" bool xp_native_details_cover(const char* path, const XpUiRect* bounds, uint8_t* crop, int y0, int rows) {
  const auto rect = *bounds;
  const std::string file(path);
  if (auto* decoder = ImageDecoderFactory::getDecoder(file)) {
    RenderConfig cfg{rect.x, rect.y, rect.w, rect.h};
    GfxRenderer::PreparedPlane plane(renderer, crop, y0, rows, renderer.getRenderMode(),
                                     renderer.grayPlanesAreAbsolute());
    if (!decoder->decodeToFramebuffer(file, renderer, cfg)) return false;
  }
  return true;
}

extern "C" void xp_native_details_placeholder(const XpUiRect* r) {
  GUI.drawCoverPlaceholder(renderer, Rect{r->x, r->y, r->w, r->h});
}

extern "C" void** xp_native_details_slot(void* raw) {
  auto& s = *static_cast<Surface*>(raw);
  return s.temporary ? &s.loan : nullptr;
}
#endif

extern "C" void xp_native_details_drop(void* raw, bool taken) {
  if (taken) coverTaken = true;
  delete static_cast<Surface*>(raw);
}
