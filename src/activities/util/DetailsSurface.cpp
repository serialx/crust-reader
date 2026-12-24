#include "DetailsSurface.h"

#include <Epub/converters/ImageDecoderFactory.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_app.h>
#include <xp_page_paint.h>

#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "util/DictHtmlPages.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace {
bool coverTaken = false;

struct CoverLoan;
// Only SDK raster resources live here. Label bytes, command storage and the last X3
// receipt belong to the Rust page.
struct Surface {
  HtmlPages pages;
  std::string cover;
  bool temporary;
  CoverLoan* loan = nullptr;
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
// The file of a temporary cover that a sleep copy can decode after the page is gone.
struct CoverLoan {
  Surface* surface;
  std::string pathToRemove;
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

struct DetailsPixels {
  uint8_t* bits;
  XpUiRect rect;
};
// Decode once against the same absolute panel coordinates used by the ditherer.
extern "C" bool xp_native_details_cover(const char* path, const XpUiRect* bounds, DetailsPixels* out) {
  const auto rect = *bounds;
  if (rect.w <= 0 || rect.w > 128 || rect.h <= 0 || rect.h > 192) return false;
  int x0, y0, x1, y1;
  if (!renderer.physicalBounds(rect, x0, y0, x1, y1)) return false;
  const int left = x0 / 8, rows = y1 - y0 + 1, bytesPerRow = x1 / 8 - left + 1;
  const int stride = renderer.getDisplayWidthBytes();
  auto crop = makeUniqueNoThrow<uint8_t[]>(rows * stride);
  auto pixels = makeUniqueNoThrow<uint8_t[]>(rows * bytesPerRow);
  if (!pixels || !crop) return false;
  memset(crop.get(), 0xff, rows * stride);
  const std::string file(path);
  if (auto* decoder = ImageDecoderFactory::getDecoder(file)) {
    RenderConfig cfg{rect.x, rect.y, rect.w, rect.h};
    GfxRenderer::PreparedPlane plane(renderer, crop.get(), y0, rows, renderer.getRenderMode(),
                                     renderer.grayPlanesAreAbsolute());
    if (!decoder->decodeToFramebuffer(file, renderer, cfg)) return false;
  }
  for (int i = 0; i < rows; ++i) memcpy(pixels.get() + i * bytesPerRow, crop.get() + i * stride + left, bytesPerRow);
  *out = {pixels.release(),
          {static_cast<int16_t>(left * 8), static_cast<int16_t>(y0), static_cast<int16_t>(bytesPerRow * 8),
           static_cast<int16_t>(rows)}};
  return true;
}
extern "C" void xp_native_details_cover_free(uint8_t* bits) { delete[] bits; }

extern "C" void xp_native_details_placeholder(const XpUiRect* r) {
  GUI.drawCoverPlaceholder(renderer, Rect{r->x, r->y, r->w, r->h});
}

extern "C" bool xp_native_details_lend(void* raw, void** out) {
  auto& s = *static_cast<Surface*>(raw);
  if (!s.temporary) return true;
  if (s.loan) return false;
  auto loan = makeUniqueNoThrow<CoverLoan>();
  if (!loan) return false;
  loan->surface = &s;
  *out = s.loan = loan.release();
  return true;
}

extern "C" void xp_native_details_unlend(void* raw) {
  const std::unique_ptr<CoverLoan> loan(static_cast<CoverLoan*>(raw));
  if (loan->surface) loan->surface->loan = nullptr;
  const auto& path = loan->pathToRemove;
  if (!path.empty() && Storage.exists(path.c_str())) Storage.remove(path.c_str());
}
#endif
extern "C" void xp_native_details_drop(void* raw) {
  auto* surface = static_cast<Surface*>(raw);
  if (auto* loan = surface->loan) {
    loan->pathToRemove.swap(surface->cover);
    loan->surface = nullptr;
    coverTaken = true;
  }
  delete surface;
}
