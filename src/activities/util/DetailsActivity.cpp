#include "DetailsActivity.h"

#include <Epub/converters/ImageDecoderFactory.h>
#include <HalStorage.h>
#include <I18n.h>
#include <xp_ffi.h>
#include <xp_page_paint.h>

#include "CrossPointSettings.h"
#include "activities/reader/DefinitionPayload.h"
#include "components/UITheme.h"
#include "util/DictHtmlPages.h"

DetailsActivity::DetailsActivity(GfxRenderer& renderer, MappedInputManager& input, DetailsSpec spec)
    : UtilityActivity("Details", renderer, input, XP_UI_UTILITY_DETAILS, 23, 2), spec(std::move(spec)) {}
void DetailsActivity::onEnter() {
  ActivityResult cancelled;
  cancelled.isCancelled = true;
  setResult(std::move(cancelled));
  UtilityActivity::onEnter();
}
bool DetailsActivity::needsLayout() const {
  return spec.descriptionHtml && descriptionRect.w > 0 && descriptionRect.h > 0 &&
         (pages.empty() || laidOutRect.w != descriptionRect.w || laidOutRect.h != descriptionRect.h);
}
void DetailsActivity::layoutDescription() {
  pages.clear();
  laidOutRect = descriptionRect;
  size_t length = spec.description.size();
  spec.descriptionHtml = xp_details_layout(reinterpret_cast<uint8_t*>(spec.description.data()), &length,
                                           descriptionRect.w, descriptionRect.h, &pages);
  if (spec.descriptionHtml) {
    pages.resize(1);
    return;
  }
  LOG_INF("DETAILS", "Styled description unavailable; using plain text");
  spec.description.resize(length);
}
void DetailsActivity::loop() {
  if (rustSceneRejected() && mappedInput.wasReleased(MappedInputManager::Button::Back)) {
    consumeRejectedInput();
    return;
  }
  bool layout;
  {
    ModelLock lock(*this);
    layout = layoutPending;
  }
  if (layout) {
    {
      RenderLock lock;
      layoutDescription();
      ModelLock model(*this);
      layoutPending = false;
    }
    requestUpdate();
    return;
  }
  UtilityActivity::loop();
}
void DetailsActivity::render(RenderLock&&) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
#endif
  XpUiScene scene{};
  if (!buildRustScene(scene)) {
    rejectRustScene();
    LOG_ERR("RUI", "Cannot build details scene");
    return;
  }
  descriptionRect.w = buildingFeedback.description.w;
  descriptionRect.h = buildingFeedback.description.h;
  const bool pending = needsLayout();
  {
    ModelLock lock(*this);
    layoutPending = pending;
  }
  if (pending) return;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath() && tryDetailsBands(scene)) return;
#endif
  paintRustScene(scene);
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
// Keep the scanned generation alive through recording, including detached replay.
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
}  // namespace

struct DetailsActivity::CoverLoan {
  DetachedRows rows;
  DetailsActivity* activity = nullptr;
  std::string pathToRemove;

  ~CoverLoan() {
    if (activity) activity->coverLoan = nullptr;
    if (!pathToRemove.empty() && Storage.exists(pathToRemove.c_str())) Storage.remove(pathToRemove.c_str());
  }

  static const DetachedRows::Operations ops;
};

const DetachedRows::Operations DetailsActivity::CoverLoan::ops{
    [](void* p, int y, int count) { return static_cast<CoverLoan*>(p)->rows.band(y, count); },
    [](void* p) { delete static_cast<CoverLoan*>(p); },
    [](void* p) { return static_cast<CoverLoan*>(p)->rows.prepare(); },
    [](void* p) { static_cast<CoverLoan*>(p)->rows.releasePixels(); }};

void DetailsActivity::onExit() {
  forgetListPresentation();
  if (coverLoan) {
    // Sleep now owns the existing file. The parent's ordinary cleanup sees an empty path.
    coverLoan->pathToRemove.swap(*temporaryCover);
    coverLoan->activity = nullptr;
    coverLoan = nullptr;
  }
  UtilityActivity::onExit();
}

bool DetailsActivity::describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& self = *static_cast<DetailsActivity*>(raw);
  switch (c.resource) {
    case Header:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = self.spec.header.c_str();
      leaf.back = true;
      return true;
    case Footer: {
      const auto hints = self.mappedInput.mapLabels(tr(STR_BACK), self.spec.actionLabel.c_str(), "",
                                                    self.spec.description.empty() ? "" : tr(STR_DETAILS));
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      return true;
    }
    case Cover:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.labels[0] = self.spec.coverPath.c_str();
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
      leaf.labels[0] = self.utilityText(c.resource);
      return leaf.labels[0] != nullptr;
  }
}

bool DetailsActivity::replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* rows, bool repeat) {
  auto& self = *static_cast<DetailsActivity*>(owner);
  const auto& receipt = self.detailReceipt;
  if (self.renderer.presentationSource() != &receipt.source || !self.arena) return false;
  auto* commands = reinterpret_cast<XpUiCommand*>(self.arena.get());
  if (repeat && rows) {
    if (!self.temporaryCover)
      return captureSleepList(self.renderer, commands, self.commandCapacity, receipt, owner, describe, *rows);
    if (self.coverLoan) return false;
    auto loan = makeUniqueNoThrow<CoverLoan>();
    if (!loan || !captureSleepList(self.renderer, commands, self.commandCapacity, receipt, owner, describe, loan->rows))
      return false;
    loan->activity = &self;
    self.coverLoan = loan.get();
    rows->adopt(loan.release(), CoverLoan::ops);
    return true;
  }
  if (!self.spec.coverPath.empty() || !self.pages.empty()) {
    DetachedRows frozen;
    if (!captureSleepList(self.renderer, commands, self.commandCapacity, receipt, owner, describe, frozen))
      return false;
    PresentationSource::deliver(frozen, use, context, rows);
    return true;
  }
  return self.replayList(
      {commands, nullptr, self.commandCapacity, 0}, receipt,
      [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
        auto& self = *static_cast<DetailsActivity*>(p);
        SleepListLeaf leaf;
        return describe(p, c, leaf) && freezeListLeaf(self.renderer, frame, c, clip, leaf);
      },
      use, context, rows);
}

[[gnu::noinline]] bool DetailsActivity::tryDetailsBands(const XpUiScene& scene) {
  // The source detaches before the scope releases its font generation.
  PageFonts scope;
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  ListBandPresentation::Receipt receipt{};
  receipt.source = {this, replay};
  receipt.commands = scene.command_count;
  frame->record(receipt);
  if (!frame->collect(rustResources(), true)) return false;
  struct Capture {
    DetailsActivity& owner;
    std::unique_ptr<DetailsCover> cover;
    int font;
  } capture{*this, nullptr, 0};
  if (const auto* c = frame->collectedResource(Cover); c && !spec.coverPath.empty()) {
    capture.cover = makeUniqueNoThrow<DetailsCover>();
    if (!capture.cover || !capture.cover->prepare(renderer, spec.coverPath, c->rect)) return false;
  }
  if (const auto* c = frame->collectedResource(Html); c && !pages.empty()) {
    capture.font = SETTINGS.getReaderFontId();
    auto* commands = reinterpret_cast<XpUiCommand*>(arena.get());
    for (unsigned i = 0; i < scene.command_count; ++i)
      if (commands[i].resource == Html) commands[i].font = capture.font;
    const auto body = pages[0]->sourceBytes();
    if (!renderer.getFontCacheManager() ||
        !xp_details_paint(body.data(), body.size(), c->rect, capture.font, &scope.owner))
      return false;
  }
  const auto freeze = [](void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& capture = *static_cast<Capture*>(raw);
    auto& self = capture.owner;
    switch (c.resource) {
      case Header:
        return frame.screenHeader(c, clip, self.spec.header.c_str(), nullptr, true);
      case Cover:
        if (capture.cover) return capture.cover->record(frame.recordingList());
        return frame.stamp(self.rustResources().resource, &self, c, clip);
      case Html:
        if (self.pages.empty()) return true;
        return frame.nativePage(self.pages[0]->sourceBytes(), capture.font, c.rect.x, c.rect.y, clip);
      case Footer:
        return frame.stamp(self.rustResources().resource, &self, c, clip);
      default:
        return frame.text(c, clip, self.utilityText(c.resource));
    }
  };
  if (!frame->freezeResources(freeze, &capture)) return false;
  if (!frame->install()) return false;
  finishPaintedScene(scene, true);
  new (&detailReceipt) ListBandPresentation::Receipt(receipt);
  frame->record(detailReceipt);
  frame->publishRecord();
  LOG_INF("FBF", "%s bands=%u", name.c_str(), frame->bands());
  return true;
}
#endif

const char* DetailsActivity::utilityText(const uint32_t h) const {
  switch (h) {
    case Title:
      return spec.title.c_str();
    case Body:
      return spec.header.c_str();
    case Author:
      return spec.author.c_str();
    case Source:
      return spec.source.c_str();
    case Metadata:
      return spec.metadata.c_str();
    case Status:
      return spec.status.c_str();
    case Copies:
      return spec.copies.c_str();
    case Holds:
      return spec.holds.c_str();
    case DescriptionHeading:
      return spec.descriptionHeading.c_str();
    case Description:
      return spec.description.c_str();
    case ActionLabel:
      return spec.actionLabel.c_str();
    default:
      return UtilityActivity::utilityText(h);
  }
}
void DetailsActivity::utilityLayout(XpUiUtilityLayout& l) const {
  l.show_cover = spec.showCover;
  l.html_description = spec.descriptionHtml;
}
void DetailsActivity::utilityHints() const {
  const auto labels = mappedInput.mapLabels(tr(STR_BACK), spec.actionLabel.c_str(), "",
                                            spec.description.empty() ? "" : tr(STR_DETAILS));
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}
bool DetailsActivity::utilityResourceValid(const uint32_t h) const {
  return h == Cover || h == Html || UtilityActivity::utilityResourceValid(h);
}
void DetailsActivity::utilityResource(const XpUiCommand& c) {
  const Rect r{c.rect.x, c.rect.y, c.rect.w, c.rect.h};
  switch (c.resource) {
    case Header:
      GUI.drawHeader(renderer, r, spec.header.c_str(), nullptr);
      break;
    case Cover:
      if (spec.coverPath.empty())
        GUI.drawCoverPlaceholder(renderer, r);
      else if (auto* decoder = ImageDecoderFactory::getDecoder(spec.coverPath)) {
        RenderConfig cfg{r.x, r.y, r.width, r.height};
        decoder->decodeToFramebuffer(spec.coverPath, renderer, cfg);
      }
      break;
    case Html:
      if (!pages.empty()) {
        const auto body = pages[0]->sourceBytes();
        xp_details_paint(body.data(), body.size(), c.rect, 0, nullptr);
      }
      break;
    default:
      UtilityActivity::utilityResource(c);
      break;
  }
}
void DetailsActivity::applyUtilityEffect(const XpUiUtilityEffect& e) {
  if (e.navigation.kind == XP_UI_ACTIVATE && e.navigation.value == 2) {
    if (spec.description.empty()) return;
    XpDefinitionNativeTransfer transfer{};
    transfer.title = &spec.title;
    transfer.text.copy = &spec.description;
    transfer.kind = XpDefinitionNativeTransfer::TextKind::Copy;
    transfer.html = spec.descriptionHtml;
    if (!xp_app_definition_open_native(&transfer)) {
      LOG_ERR("DETAILS", "OOM: description viewer");
      return;
    }
    resultHandler = nullptr;
  } else
    UtilityActivity::applyUtilityEffect(e);
}
