#include "DetailsSurface.h"

#include <Epub/converters/ImageDecoderFactory.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_app.h>

#include <optional>

#include "activities/RustActivityAdapter.h"
#include "components/UITheme.h"
#include "util/DictHtmlPages.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace {
enum Resource : uint32_t { Header = 1000, Footer, Cover, Html };
bool coverTaken = false;

// Only SDK raster resources and the last X3 receipt live here. Label bytes
// and command storage belong to the Rust page until forget or teardown.
struct Surface {
  HtmlPages pages;
  std::string cover;
  bool temporary;
  const char* labels[12]{};
  const char* text(uint32_t h) const {
    if (h == 1 || h == 2) return labels[h - 1];
    return h >= 16 && h <= 25 ? labels[h - 14] : nullptr;
  }
  void draw(const XpUiCommand& c);
  XpUiPaint resources();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct CoverLoan;
  CoverLoan* coverLoan = nullptr;
  std::optional<ListBandPresentation::Receipt> detailReceipt;
  XpUiCommand* commands = nullptr;
  static bool describe(void*, const XpUiCommand&, SleepListLeaf&);
  bool prepare(ListBandPresentation&, const XpUiScene&, const DetailsFrame&, PresentationSource::Replay);
#endif
};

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
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern "C" void xp_native_details_forget(void* raw) {
  auto& receipt = static_cast<Surface*>(raw)->detailReceipt;
  if (receipt) {
    renderer.forgetPresentation(&receipt->source);
    receipt.reset();
  }
}
#else
extern "C" void xp_native_details_forget(void*) {}
#endif
#if !FREEINK_BAND_ONLY
extern "C" bool xp_native_details_buffered(void* raw, const XpUiScene* scene, const char* const* labels) {
  auto& s = *static_cast<Surface*>(raw);
  memcpy(s.labels, labels, sizeof(s.labels));
  auto paint = s.resources();
  return renderer.drawUiScene(*scene, &paint);
}
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
struct PageFonts {
  const XpLoadedFonts* owner = nullptr;
  PageFonts() = default;
  PageFonts(const PageFonts&) = delete;
  PageFonts& operator=(const PageFonts&) = delete;
  ~PageFonts() {
    if (owner) xp_font_frame_end(owner);
  }
};

struct DetailsCover {
  std::unique_ptr<uint8_t[]> pixels;
  int left, top, rows, bytesPerRow;

  // Decode once against the same absolute panel coordinates used by the ditherer.
  bool prepare(GfxRenderer& renderer, const std::string& path, XpUiRect rect) {
    if (rect.w <= 0 || rect.w > 128 || rect.h <= 0 || rect.h > 192) return false;
    int x0, y0, x1, y1;
    if (!renderer.physicalBounds(rect, x0, y0, x1, y1)) return false;
    left = x0 / 8;
    top = y0;
    rows = y1 - y0 + 1;
    bytesPerRow = x1 / 8 - left + 1;
    const int stride = renderer.getDisplayWidthBytes();
    auto crop = makeUniqueNoThrow<uint8_t[]>(rows * stride);
    pixels = makeUniqueNoThrow<uint8_t[]>(rows * bytesPerRow);
    if (!pixels || !crop) return false;
    memset(crop.get(), 0xff, rows * stride);
    if (auto* decoder = ImageDecoderFactory::getDecoder(path)) {
      RenderConfig cfg{rect.x, rect.y, rect.w, rect.h};
      GfxRenderer::PreparedPlane plane(renderer, crop.get(), top, rows, renderer.getRenderMode(),
                                       renderer.grayPlanesAreAbsolute());
      if (!decoder->decodeToFramebuffer(path, renderer, cfg)) return false;
    }
    for (int i = 0; i < rows; ++i) memcpy(pixels.get() + i * bytesPerRow, crop.get() + i * stride + left, bytesPerRow);
    return true;
  }

  bool record(XpUiPlan* plan) const {
    const XpUiRect bounds{static_cast<int16_t>(left * 8), static_cast<int16_t>(top),
                          static_cast<int16_t>(bytesPerRow * 8), static_cast<int16_t>(rows)};
    const XpPlanImage image{
        pixels.get(), bounds, static_cast<uint16_t>(bounds.w), static_cast<uint16_t>(bounds.h), 0, 0, 1};
    xp_ui_plan_image(plan, &image, {0, 0, residentpanel::width(), residentpanel::height()},
                     GfxRenderer::LandscapeCounterClockwise, false);
    return xp_ui_plan_ready(plan);
  }
};
struct Surface::CoverLoan {
  DetailsCoverRows rows{nullptr, nullptr, this};
  Surface* surface = nullptr;
  std::string pathToRemove;
};
static_assert(sizeof(DetailsCoverRows) == sizeof(DetachedRows));

bool Surface::describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& self = *static_cast<Surface*>(raw);
  switch (c.resource) {
    case Header:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = self.labels[1];
      leaf.back = true;
      return true;
    case Footer: {
      const auto hints =
          mappedInputManager.mapLabels(tr(STR_BACK), self.labels[10], "", !*self.labels[9] ? "" : tr(STR_DETAILS));
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      return true;
    }
    case Cover:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.labels[0] = self.cover.c_str();
      if (*leaf.labels[0]) {
        leaf.kind = SleepListLeaf::Kind::Prepared;
        leaf.prepared = {[](GfxRenderer& renderer, const XpUiCommand& c, const SleepListLeaf& leaf) -> void* {
                           auto cover = makeUniqueNoThrow<DetailsCover>();
                           if (!cover || !cover->prepare(renderer, leaf.labels[0], c.rect)) return nullptr;
                           return cover.release();
                         },
                         [](void* cover) { delete static_cast<DetailsCover*>(cover); }, nullptr, 0, 0};
      }
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& leaf) {
        if (!*leaf.labels[0]) {
          return frame.stamp(
              [](void* raw, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) {
                GUI.drawCoverPlaceholder(*static_cast<GfxRenderer*>(raw),
                                         Rect{c->rect.x, c->rect.y, c->rect.w, c->rect.h});
              },
              &renderer, c, clip);
        }
        auto* cover = static_cast<DetailsCover*>(leaf.prepared.owner);
        if (!cover) return false;
        return cover->record(frame.recordingList());
      };
      return true;
    case Html: {
      if (self.pages.empty()) return false;
      const auto body = self.pages[0]->sourceBytes();
      leaf.kind = SleepListLeaf::Kind::PreparedBytes;
      leaf.labels[0] = reinterpret_cast<const char*>(body.data());
      leaf.prepared = {[](GfxRenderer& renderer, const XpUiCommand& c, const SleepListLeaf& leaf) -> void* {
                         auto fonts = makeUniqueNoThrow<PageFonts>();
                         if (!fonts || !renderer.getFontCacheManager() ||
                             !xp_details_paint(reinterpret_cast<const uint8_t*>(leaf.labels[0]), leaf.prepared.size,
                                               c.rect, c.font, &fonts->owner))
                           return nullptr;
                         return fonts.release();
                       },
                       [](void* fonts) { delete static_cast<PageFonts*>(fonts); }, nullptr, body.size(),
                       self.pages[0]->visibleTextOffset};
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& leaf) {
        return frame.nativePage({reinterpret_cast<const uint8_t*>(leaf.labels[0]), leaf.prepared.size}, c.font,
                                c.rect.x, c.rect.y, clip);
      };
      return true;
    }
    default:
      leaf.labels[0] = self.text(c.resource);
      return leaf.labels[0] != nullptr;
  }
}

}  // namespace

extern "C" bool xp_native_details_loan(void* raw, XpUiScene* scene, bool* temporary, bool* prepared) {
  auto& s = *static_cast<Surface*>(raw);
  if (!s.detailReceipt || renderer.presentationSource() != &s.detailReceipt->source || !s.commands) return false;
  scene->commands = s.commands;
  scene->command_count = s.detailReceipt->commands;
  *temporary = s.temporary;
  *prepared = !s.cover.empty() || !s.pages.empty();
  return true;
}

extern "C" void xp_native_details_unlink(void* raw) {
  auto& loan = *static_cast<Surface::CoverLoan*>(raw);
  if (loan.surface) loan.surface->coverLoan = nullptr;
  std::string path;
  path.swap(loan.pathToRemove);
  if (!path.empty() && Storage.exists(path.c_str())) Storage.remove(path.c_str());
}

extern "C" void xp_native_details_release(void* raw) { delete static_cast<Surface::CoverLoan*>(raw); }

bool deliverDetailsBands(void* owner, const DetailsCopy& copy, PresentationSource::Use use, void* context,
                         DetachedRows* rows, bool repeat) {
  auto& self = *static_cast<Surface*>(owner);
  const auto& receipt = *self.detailReceipt;
  auto* commands = self.commands;
  if (copy.cover) {
    if (self.coverLoan) return false;
    auto loan = makeUniqueNoThrow<Surface::CoverLoan>();
    DetachedRows frozen;
    if (!loan || !captureSleepList(renderer, commands, 23, receipt, owner, Surface::describe, frozen)) return false;
    frozen.take(loan->rows.owner, loan->rows.operations);
    loan->surface = &self;
    self.coverLoan = loan.release();
    *copy.cover = &self.coverLoan->rows;
    return true;
  }
  if (repeat) return captureSleepList(renderer, commands, 23, receipt, owner, Surface::describe, *rows);
  if (copy.frozen) {
    DetachedRows frozen;
    if (!captureSleepList(renderer, commands, 23, receipt, owner, Surface::describe, frozen)) return false;
    PresentationSource::deliver(frozen, use, context, rows);
    return true;
  }
  return RustActivityAdapter::replayFrame(
      renderer, {commands, nullptr, 23, 0}, receipt, self.resources(),
      [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
        SleepListLeaf leaf;
        return Surface::describe(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
      },
      use, context, rows);
}

namespace {
bool Surface::prepare(ListBandPresentation& frame, const XpUiScene& scene, const DetailsFrame& args,
                      PresentationSource::Replay replay) {
  commands = const_cast<XpUiCommand*>(scene.commands);
  auto& receipt = detailReceipt.emplace();
  receipt.source = {this, replay};
  receipt.commands = scene.command_count;
  frame.record(receipt);
  if (!frame.collect(resources(), true)) return false;
  struct Capture {
    Surface& owner;
    std::unique_ptr<DetailsCover> cover;
    int font;
  } capture{*this, nullptr, 0};
  if (const auto* c = frame.collectedResource(Cover); c && !cover.empty()) {
    capture.cover = makeUniqueNoThrow<DetailsCover>();
    if (!capture.cover || !capture.cover->prepare(renderer, cover, c->rect)) return false;
  }
  if (const auto* c = frame.collectedResource(Html); c && !pages.empty()) {
    capture.font = args.font;

    for (unsigned i = 0; i < scene.command_count; ++i)
      if (commands[i].resource == Html) commands[i].font = capture.font;
    const auto body = pages[0]->sourceBytes();
    if (!renderer.getFontCacheManager() ||
        !xp_details_paint(body.data(), body.size(), c->rect, capture.font, args.fonts))
      return false;
  }
  const auto freeze = [](void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& capture = *static_cast<Capture*>(raw);
    auto& self = capture.owner;
    switch (c.resource) {
      case Header:
        return frame.screenHeader(c, clip, self.labels[1], nullptr, true);
      case Cover:
        if (capture.cover) return capture.cover->record(frame.recordingList());
        return frame.stamp(self.resources().resource, &self, c, clip);
      case Html:
        if (self.pages.empty()) return true;
        return frame.nativePage(self.pages[0]->sourceBytes(), capture.font, c.rect.x, c.rect.y, clip);
      case Footer:
        return frame.stamp(self.resources().resource, &self, c, clip);
      default:
        return frame.text(c, clip, self.text(c.resource));
    }
  };
  return frame.freezeResources(freeze, &capture) && frame.install();
}
}  // namespace
bool prepareDetailsBands(void* raw, const DetailsFrame& args, ListBandPresentation& frame, const XpUiScene& scene,
                         PresentationSource::Replay replay) {
  auto& s = *static_cast<Surface*>(raw);
  memcpy(s.labels, args.labels, sizeof(s.labels));
  return s.prepare(frame, scene, args, replay);
}
#endif
extern "C" void xp_native_details_drop(void* raw) {
  auto* surface = static_cast<Surface*>(raw);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (auto* loan = surface->coverLoan) {
    loan->pathToRemove.swap(surface->cover);
    loan->surface = nullptr;
    coverTaken = true;
  }
#endif
  delete surface;
}
