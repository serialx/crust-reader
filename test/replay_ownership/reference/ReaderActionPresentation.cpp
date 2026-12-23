// Reference only. The native label owner as the firmware shipped it before the viewer moved to Rust (RP30).
// p19, p20, h2 and dictionary_ui compare the Rust owner in app/epub/render/actions.rs with it.
#include "ReaderActionPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !defined(XP_HOME_BAND_TEST)
#include <Logging.h>
#include <Memory.h>
#include <esp_memory_utils.h>

#include <cstring>

namespace {
using Frame = ListBandPresentation;

Frame::Popup message(const ReaderActionLabels& labels, unsigned index) {
  Frame::Popup label{};
  label.kind = Frame::Popup::Kind::Message;
  label.message = labels.messages[index];
  label.value = labels.progress[index] == ReaderActionLabels::noProgress ? INT16_MIN : labels.progress[index];
  return label;
}
}  // namespace

bool ReaderActionPresentation::prepare(Frame& frame, const ReaderActionLabels& labels) {
  for (unsigned i = 0; i < 2 && labels.messages[i]; ++i) {
    if (!frame.capturePopup(message(labels, i), i)) return false;
    ++frame.popupCount;
  }
  return true;
}

struct ReaderActionPresentation::Active {
  GfxRenderer& renderer;
  PresentationSource root;
  const ReaderActionLabels& labels;
  Remember remember;
  PresentationSource::Use use;
  void* context;
  PresentationRows* page = nullptr;
  std::unique_ptr<Frame> frame;
  bool delivered = false;

  bool prepareFrame() {
    if (frame) return true;
    auto candidate = makeUniqueNoThrow<Frame>(renderer, XpUiScene{});
    if (!candidate ||
        !candidate->prepareRaster(
            [](void* p, const XpGlyphTarget& t) {
              return static_cast<PresentationRows*>(p)->paintRows(t.buffer, t.originY, t.rows);
            },
            page, nullptr) ||
        !prepare(*candidate, labels))
      return false;
    frame = std::move(candidate);
    return true;
  }

  bool popup(const PopupRequest& request) {
    if (request.options) return false;
    unsigned index = labels.messages[0] ? (labels.messages[1] ? 2 : 1) : 0;
    auto next = labels;
    if (request.message) {
      if (index == 2) return false;
      next.messages[index] = request.message;
      next.progress[index] = ReaderActionLabels::noProgress;
    } else {
      if (!index || request.progress < 0 || request.progress > 100) return false;
      --index;
      if (labels.progress[index] != ReaderActionLabels::noProgress && request.progress < labels.progress[index])
        return false;
      const auto bounds = BaseTheme::popupBounds(renderer, labels.messages[index]);
      if (bounds.x != request.bounds.x || bounds.y != request.bounds.y || bounds.width != request.bounds.width ||
          bounds.height != request.bounds.height)
        return false;
      next.progress[index] = static_cast<uint8_t>(request.progress);
    }
    if (!prepareFrame()) return false;
    const auto label = message(next, index);
    if (!frame->capturePopup(label, index)) return false;
    frame->popupCount = index + 1;
    if (!frame->paintRows(frame->scratch.get(), residentpanel::first(), residentpanel::firstRows()) ||
        !frame->install())
      return false;
    request.refresh(renderer);
    if (frame->complete && frame->completedRows == residentpanel::height() && esp_ptr_in_drom(label.message) &&
        remember(root.owner, next))
      renderer.publishPresentation(root.owner, root.replay);
    LOG_INF("FBF", "Reader action popup bands=%u", frame->bands());
    return true;
  }

  static void visit(void* p, PresentationRows& rows) {
    auto& self = *static_cast<Active*>(p);
    self.page = &rows;
    if (self.labels.messages[0] && !self.prepareFrame()) return;
    PresentationRows view{&self,
                          [](void* ctx, uint8_t* dst, int first, int n) {
                            auto& a = *static_cast<Active*>(ctx);
                            return a.frame ? a.frame->paintRows(dst, first, n) : a.page->paintRows(dst, first, n);
                          },
                          [](void* ctx, const PopupRequest& req) { return static_cast<Active*>(ctx)->popup(req); }};
    self.use(self.context, view);
    self.delivered = true;
  }
};

struct ReaderActionPresentation::Detached {
  GfxRenderer& renderer;
  ReaderActionLabels labels;
  GfxRenderer::Orientation orientation;
  DetachedRows page;
  std::unique_ptr<Frame> frame;

  Detached(GfxRenderer& renderer, ReaderActionLabels labels)
      : renderer(renderer), labels(labels), orientation(renderer.getOrientation()) {}

  static bool pixels(void* p) {
    auto& self = *static_cast<Detached*>(p);
    if (self.frame) return true;
    if (!self.page.prepare()) return false;
    auto frame = makeUniqueNoThrow<Frame>(self.renderer, XpUiScene{});
    if (!frame) return false;
    frame->accountUnderlay(self.page.planBytes());
    const auto previous = self.renderer.getOrientation();
    self.renderer.setOrientation(self.orientation);
    bool ready = frame->prepareRaster(
                     [](void* p, const XpGlyphTarget& t) {
                       const auto* band = static_cast<DetachedRows*>(p)->band(t.originY, t.rows);
                       if (!band) return false;
                       memcpy(t.buffer, band, t.bufferLen);
                       return true;
                     },
                     &self.page, nullptr) &&
                 prepare(*frame, self.labels);
    self.renderer.setOrientation(previous);
    if (!ready) return false;
    self.frame = std::move(frame);
    return true;
  }
  static const uint8_t* band(void* p, int first, int count) {
    auto& frame = *static_cast<Detached*>(p)->frame;
    if (!frame.paintRows(frame.scratch.get(), first, count)) return nullptr;
    return frame.scratch.get();
  }
};

bool ReaderActionPresentation::replay(GfxRenderer& renderer, PresentationSource root,
                                      PresentationSource::Replay paintPage, ReaderActionLabels labels,
                                      Remember remember, PresentationSource::Use use, void* context,
                                      DetachedRows* detached, bool repeat) {
  if (!detached) {
    Active current{renderer, root, labels, remember, use, context};
    return paintPage(root.owner, Active::visit, &current, nullptr, false) && current.delivered;
  }
  if (!labels.messages[0]) return paintPage(root.owner, nullptr, nullptr, detached, repeat);
  auto item = makeUniqueNoThrow<Detached>(renderer, labels);
  if (!item) return false;
  item->page.allowChangedSource = detached->allowChangedSource;
  if (!paintPage(root.owner, nullptr, nullptr, &item->page, repeat) || !Detached::pixels(item.get())) return false;
  static constexpr DetachedRows::Operations once{Detached::band,
                                                 [](void* p) { delete static_cast<Detached*>(p); },
                                                 nullptr,
                                                 nullptr,
                                                 nullptr,
                                                 [](void* p) -> size_t {
                                                   const auto& frame = static_cast<Detached*>(p)->frame;
                                                   return frame ? frame->planBytes() : 0;
                                                 }};
  static constexpr DetachedRows::Operations twice{Detached::band,
                                                  once.release,
                                                  Detached::pixels,
                                                  [](void* p) {
                                                    auto& self = *static_cast<Detached*>(p);
                                                    self.frame.reset();
                                                    self.page.releasePixels();
                                                  },
                                                  nullptr,
                                                  once.planBytes};
  // A page that owns only frozen pixels cannot be kept across two sleep updates.
  const bool canRepeat = repeat && item->page.canReleasePixels();
  detached->adopt(item.release(), canRepeat ? twice : once);
  return true;
}
#endif
