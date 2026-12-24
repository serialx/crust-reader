#include "PopupPresentation.h"

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FontCacheManager.h>
#include <Memory.h>
#include <esp_memory_utils.h>
#include <xp_app.h>

#include <algorithm>
#include <cstring>

#include "ResidentImageFrame.h"

namespace {
using Frame = ListBandPresentation;
using Popup = Frame::Popup;

class PopupPresentation final : public OwnedPresentation {
  GfxRenderer& renderer;
  GfxRenderer::Orientation orientation;
  std::unique_ptr<Popup[]> messages;
  std::unique_ptr<char[]> text;
  std::unique_ptr<Rect[]> progressBoxes;
  Rect bounds{};
  unsigned count = 0;
  bool whiteUnderlay = false;
  bool clearBeforeNextPopup = false;

  struct Snapshot {
    PopupPresentation& overlay;
    DetachedRows parentRows;
    std::unique_ptr<Frame> frame;

    const bool reuseParentStrip;
    Snapshot(PopupPresentation& overlay, bool reuse) : overlay(overlay), reuseParentStrip(reuse) { overlay.retain(); }
    ~Snapshot() { overlay.release(); }

    static bool prepare(void* raw) {
      auto& self = *static_cast<Snapshot*>(raw);
      if (self.frame) return true;
      if (self.parentRows && !self.parentRows.prepare()) return false;
      const auto& overlay = self.overlay;
      auto frame = makeUniqueNoThrow<Frame>(overlay.renderer, XpUiScene{});
      if (!frame) return false;
      frame->accountUnderlay(self.parentRows.planBytes());
      const auto orientation = overlay.renderer.getOrientation();
      overlay.renderer.setOrientation(overlay.orientation);
      auto* shared = self.reuseParentStrip ? self.parentRows.redrawScratch() : nullptr;
      const bool ok = frame->prepareRaster(
                          [](void* raw, const XpGlyphTarget& band) {
                            auto& page = static_cast<Snapshot*>(raw)->parentRows;
                            if (page) {
                              const auto* src = page.band(band.originY, band.rows);
                              if (!src) return false;
                              if (band.buffer != src) memcpy(band.buffer, src, band.bufferLen);
                            } else {
                              memset(band.buffer, 0xff, band.bufferLen);
                            }
                            return true;
                          },
                          &self, nullptr, shared) &&
                      frame->prepareMessages(overlay.messages.get(), overlay.count);
      overlay.renderer.setOrientation(orientation);
      if (ok) self.frame = std::move(frame);
      return ok;
    }
    static const uint8_t* band(void* raw, int first, int rows) {
      auto& self = *static_cast<Snapshot*>(raw);
      return self.frame->preparedBand(first, rows);
    }
  };

  std::unique_ptr<Snapshot> capture(bool repeat, bool allowChanged, bool useWhite, bool forSleep = false,
                                    bool immediate = false) {
    const bool plain = std::all_of(messages.get(), messages.get() + count, [](const Popup& p) {
      return p.kind == Popup::Kind::Message && p.value == INT16_MIN;
    });
    auto snap = makeUniqueNoThrow<Snapshot>(*this, (forSleep || immediate) && plain);
    if (!snap) return {};
    snap->parentRows.allowChangedSource = allowChanged;
    snap->parentRows.forSleep = forSleep;
    if (!whiteUnderlay && root() && !root()->captureDetachedRows(snap->parentRows, repeat)) {
      if (!useWhite) return {};
      replaceUnderlay(nullptr);
      snap->parentRows.reset();
    }
    if (!Snapshot::prepare(snap.get())) return {};
    return snap;
  }

  static bool rows(OwnedPresentation* overlay, Use use, void* context, DetachedRows* out, bool repeat) {
    auto snap = static_cast<PopupPresentation*>(overlay)->capture(repeat, out && out->allowChangedSource, false,
                                                                  out && out->forSleep);
    if (!snap) return false;
    static constexpr DetachedRows::Operations once{
        Snapshot::band,
        [](void* p) { delete static_cast<Snapshot*>(p); },
        nullptr,
        nullptr,
        [](void* p) { return static_cast<Snapshot*>(p)->frame->redrawRasterStrip(); },
        [](void* p) -> size_t {
          const auto& frame = static_cast<Snapshot*>(p)->frame;
          return frame ? frame->planBytes() : 0;
        }};
    static constexpr DetachedRows::Operations twice{Snapshot::band,
                                                    once.release,
                                                    Snapshot::prepare,
                                                    [](void* p) {
                                                      auto& s = *static_cast<Snapshot*>(p);
                                                      s.frame.reset();
                                                      s.parentRows.releasePixels();
                                                    },
                                                    once.redrawScratch,
                                                    once.planBytes};
    const bool reusable = repeat && (!snap->parentRows || snap->parentRows.canReleasePixels());
    DetachedRows frozen;
    frozen.adopt(snap.release(), reusable ? twice : once);
    PresentationSource::deliver(frozen, use, context, out);
    return true;
  }
  static constexpr Operations LAYER{rows, destroy<PopupPresentation>};

  __attribute__((noinline)) bool setMessages(const PopupPresentation* old, const PopupRequest& request) {
    const bool progress = !request.message;
    bounds = request.bounds;
    // The new centered box completely covers trailing boxes of the same height and smaller width.
    unsigned keep = old ? old->count : 0;
    if (!progress) {
      while (keep && old->messages[keep - 1].kind == Popup::Kind::Message) {
        const Rect previous = BaseTheme::popupBounds(renderer, old->messages[keep - 1].message);
        if (previous.y != bounds.y || previous.height != bounds.height || previous.width > bounds.width) break;
        --keep;
      }
    }
    const bool update = progress && keep && old->bounds.x == bounds.x && old->bounds.y == bounds.y &&
                        old->bounds.width == bounds.width && old->bounds.height == bounds.height;
    count = keep + (update ? 0 : 1);
    messages = makeUniqueNoThrow<Popup[]>(count);
    if (!messages) return false;
    for (unsigned i = 0; i < keep; ++i) messages[i] = old->messages[i];
    auto& last = messages[count - 1];
    if (!progress) {
      last.kind = Popup::Kind::Message;
      last.message = request.message;
    } else {
      if (!update) {
        last.kind = Popup::Kind::Progress;
        last.progressBounds = &bounds;
      }
      last.value = request.progress;
    }
    unsigned orphanProgress = 0;
    size_t bytes = 0;
    for (unsigned i = 0; i < count; ++i) {
      const auto& m = messages[i];
      if (m.kind == Popup::Kind::Progress) ++orphanProgress;
      if (m.kind == Popup::Kind::Message && !esp_ptr_in_drom(m.message)) bytes += strlen(m.message) + 1;
    }
    if (bytes) {
      text = makeUniqueNoThrow<char[]>(bytes);
      if (!text) return false;
    }
    if (orphanProgress) {
      progressBoxes = makeUniqueNoThrow<Rect[]>(orphanProgress);
      if (!progressBoxes) return false;
    }
    unsigned index = 0;
    char* at = text.get();
    for (unsigned i = 0; i < count; ++i) {
      auto& m = messages[i];
      if (m.kind == Popup::Kind::Progress) {
        progressBoxes[index] = *m.progressBounds;
        m.progressBounds = &progressBoxes[index++];
      } else if (!esp_ptr_in_drom(m.message)) {
        const auto length = strlen(m.message) + 1;
        memcpy(at, m.message, length);
        m.message = at;
        at += length;
      }
    }
    return true;
  }

 public:
  PopupPresentation(GfxRenderer& renderer, const PresentationSource* parent)
      : OwnedPresentation(LAYER, parent), renderer(renderer), orientation(renderer.getOrientation()) {}

  static PopupPresentation* current(GfxRenderer& renderer) {
    auto* owned = OwnedPresentation::from(renderer.displayedSource());
    return owned && owned->isOverlay() ? static_cast<PopupPresentation*>(owned) : nullptr;
  }

  void clearWorkingCanvas() { clearBeforeNextPopup = true; }

  bool show(const PopupRequest& request) {
    auto* old = current(renderer);
    whiteUnderlay = old && (old->clearBeforeNextPopup || old->whiteUnderlay);
    if (!setMessages(old && !old->clearBeforeNextPopup ? old : nullptr, request)) return false;
    const bool outgoing = OwnedPresentation::from(root()) != nullptr;
    auto snap = capture(false, false, !outgoing, false, true);
    if (!snap && outgoing) {
      if (auto* cache = renderer.getFontCacheManager()) cache->releaseSdFontCaches();
      snap = capture(false, false, true, false, true);
    }
    const int first = residentpanel::first();
    if (!snap || !snap->frame->preparedBand(first, residentpanel::firstRows()) || !snap->frame->install(true))
      return false;
    request.refresh(renderer);
    renderer.publishPresentation(this);
    return true;
  }
};
}  // namespace

bool presentTransientPopup(GfxRenderer& renderer, const PopupRequest& request) {
  auto* next = new (std::nothrow) PopupPresentation(renderer, renderer.presentationSource());
  if (!next) return false;
  const bool shown = next->show(request);
  next->release();
  return shown;
}

extern GfxRenderer renderer;

extern "C" void xp_native_book_index_complete() {
  if (auto* popup = PopupPresentation::current(renderer)) popup->clearWorkingCanvas();
}

bool restorePopupUnderlay(GfxRenderer& renderer, const PresentationSource* origin) {
  if (!origin) return false;
  struct Recovery {
    GfxRenderer& renderer;
    const PresentationSource* origin;
    bool restored = false;
  } recovery{renderer, origin};
  auto* owned = OwnedPresentation::from(origin);
  if (owned) owned->retain();
  origin->withPresentationRows(
      [](void* raw, PresentationRows& rows) {
        auto& recovery = *static_cast<Recovery*>(raw);
        auto& renderer = recovery.renderer;
        ResidentImageFrame frame(
            renderer,
            [](void* p, const XpGlyphTarget& band, uint8_t) {
              return static_cast<PresentationRows*>(p)->paintRows(band.buffer, band.originY, band.rows);
            },
            &rows);
        if (!frame.install(display.isInverted())) return;
        renderer.displayBuffer();
        renderer.publishPresentation(recovery.origin);
        recovery.restored = true;
      },
      &recovery);
  if (owned) owned->release();
  return recovery.restored;
}

extern "C" bool xp_native_restore_navigation(XpSplashReplay expectedSplash) {
  const auto* origin = renderer.navigationOrigin();
  if (!origin) {
    origin = renderer.presentationSource();
    if (!renderer.isDirectPresentation(origin, expectedSplash)) return false;
  }
  return restorePopupUnderlay(renderer, origin);
}
#endif
