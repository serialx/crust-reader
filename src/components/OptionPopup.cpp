#include "OptionPopup.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <PresentationSource.h>

#include <cstring>

#include "ListBandPresentation.h"
#include "fontIds.h"

extern MappedInputManager mappedInputManager;

extern GfxRenderer renderer;

namespace {
struct DialogRows {
  DetachedRows page;
  std::unique_ptr<ListBandPresentation> frame;
  std::unique_ptr<SavedOptionDialog> saved;
  int selection;
  GfxRenderer::Orientation orientation;

#if FREEINK_UC8253_RESIDENT_ONLY && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
  bool prepareWhite(const OptionPopup* live) {
    if (frame) return true;
    auto next = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
    if (!next) return false;
    const auto previous = renderer.getOrientation();
    renderer.setOrientation(orientation);
    const bool ready = next->prepareWhiteOption(live, saved.get(), selection);
    renderer.setOrientation(previous);
    if (ready) frame = std::move(next);
    return ready;
  }
#endif

  bool prepare(const OptionPopup* live) {
    if (frame) return true;
    if (page && !page.prepare()) return false;
    auto next = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
    if (!next) return false;
    next->accountUnderlay(page.planBytes());
    ListBandPresentation::Popup option{};
    option.value = selection;
    if (live) {
      option.kind = ListBandPresentation::Popup::Kind::Options;
      option.options = live;
    } else {
      option.kind = ListBandPresentation::Popup::Kind::SavedOptions;
      option.saved = saved.get();
    }
    auto paint = [](void* p, const XpGlyphTarget& target) {
      const auto* band = static_cast<DetachedRows*>(p)->band(target.originY, target.rows);
      if (!band) return false;
      memcpy(target.buffer, band, target.bufferLen);
      return true;
    };
    const auto previous = renderer.getOrientation();
    renderer.setOrientation(orientation);
    const bool ready =
        (page ? next->prepareRaster(paint, &page, nullptr) : next->prepareWhite()) && next->prepareOption(option);
    renderer.setOrientation(previous);
    if (ready) frame = std::move(next);
    return ready;
  }
};
}  // namespace

bool OptionPopup::wrapRows(DetachedRows& page, int selection, bool repeat) const {
  auto dialog = makeUniqueNoThrow<DialogRows>();
  if (!dialog) return false;
  dialog->selection = selection;
  dialog->orientation = renderer.getOrientation();
  dialog->page.swap(page);
  if (!dialog->prepare(this)) return false;
  if (repeat) {
    dialog->saved = SavedOptionDialog::capture(*this);
    if (!dialog->saved) return false;
  }
  static constexpr DetachedRows::Operations once{
      [](void* p, int y, int n) { return static_cast<DialogRows*>(p)->frame->preparedBand(y, n); },
      [](void* p) { delete static_cast<DialogRows*>(p); },
      nullptr,
      nullptr,
      nullptr,
      [](void* p) -> size_t {
        const auto& frame = static_cast<DialogRows*>(p)->frame;
        return frame ? frame->planBytes() : 0;
      }};
  static constexpr DetachedRows::Operations twice{once.band,
                                                  once.release,
                                                  [](void* p) { return static_cast<DialogRows*>(p)->prepare(nullptr); },
                                                  [](void* p) {
                                                    auto& self = *static_cast<DialogRows*>(p);
                                                    self.frame.reset();
                                                    self.page.releasePixels();
                                                  },
                                                  nullptr,
                                                  once.planBytes};
  page.adopt(dialog.release(), repeat ? twice : once);
  return true;
}

#if FREEINK_UC8253_RESIDENT_ONLY
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
// E6 removes this synchronous bridge when Rust owns the presentation.
extern "C" XpUiPlan* xp_epub_white_option_plan(const OptionPopup*, const SavedOptionDialog*, int32_t selection,
                                               size_t budget, uint32_t* generation, bool sd);

bool ListBandPresentation::prepareWhiteOption(const OptionPopup* live, const SavedOptionDialog* saved, int selection) {
  if (!prepareWhite() || !reservePopupPlans(1)) return false;
  const auto used = planBytes();
  if (used >= 24 * 1024) return false;
  popupPlans[0].reset(xp_epub_white_option_plan(live, saved, selection, 24 * 1024 - used, &fontGeneration,
                                                renderer.isSdCardFont(UI_12_FONT_ID)));
  if (!popupPlans[0]) return false;
  popupCount = 1;
  return true;
}

static bool wrapWhiteRows(const OptionPopup& popup, DetachedRows& rows, int selection, bool repeat) {
  auto dialog = makeUniqueNoThrow<DialogRows>();
  if (!dialog) return false;
  dialog->selection = selection;
  dialog->orientation = renderer.getOrientation();
  if (!dialog->prepareWhite(&popup)) return false;
  if (repeat) {
    dialog->saved = SavedOptionDialog::capture(popup);
    if (!dialog->saved) return false;
  }
  static constexpr DetachedRows::Operations once{
      [](void* p, int y, int n) { return static_cast<DialogRows*>(p)->frame->preparedBand(y, n); },
      [](void* p) { delete static_cast<DialogRows*>(p); },
      nullptr,
      nullptr,
      nullptr,
      [](void* p) -> size_t {
        const auto& frame = static_cast<DialogRows*>(p)->frame;
        return frame ? frame->planBytes() : 0;
      }};
  static constexpr DetachedRows::Operations twice{
      once.band,
      once.release,
      [](void* p) { return static_cast<DialogRows*>(p)->prepareWhite(nullptr); },
      [](void* p) { static_cast<DialogRows*>(p)->frame.reset(); },
      nullptr,
      once.planBytes};
  rows.adopt(dialog.release(), repeat ? twice : once);
  return true;
}
#endif

void OptionPopup::presentOnWhite(GfxRenderer& target) {
  const auto selection = currentSelection();
  DialogRows dialog;
  dialog.selection = selection;
  dialog.orientation = target.getOrientation();
  const int first = residentpanel::first();
#if XP_STRIP_RENDER || defined(XP_APP_TEST)
  if (!dialog.prepare(this)) return;
#else
  if (!dialog.prepareWhite(this)) return;
#endif
  if (!dialog.frame->preparedBand(first, residentpanel::firstRows()) || !dialog.frame->install()) return;
  publishGeometry();
  target.displayBuffer();
  paintedSelection = selection;
  paintedOrientation = static_cast<uint8_t>(dialog.orientation);
  target.publishPresentation(
      this, [](void* raw, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
        auto& popup = *static_cast<OptionPopup*>(raw);
        const auto previous = renderer.getOrientation();
        renderer.setOrientation(static_cast<GfxRenderer::Orientation>(popup.paintedOrientation));
        DetachedRows rows;
#if XP_STRIP_RENDER || defined(XP_APP_TEST)
        const bool ready = popup.wrapRows(rows, popup.paintedSelection, repeat);
#else
        const bool ready = wrapWhiteRows(popup, rows, popup.paintedSelection, repeat);
#endif
        renderer.setOrientation(previous);
        if (ready) PresentationSource::deliver(rows, use, context, detached);
        return ready;
      });
}
#endif

static void paintOptionHints(GfxRenderer& renderer) {
  const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}

void OptionPopup::paintFrozen(GfxRenderer& renderer, int selection) const {
  paintOptionHints(renderer);
  paintDialog<true>(renderer, selection);
}

std::unique_ptr<SavedOptionDialog> SavedOptionDialog::capture(const OptionPopup& popup) {
  auto copy = makeUniqueNoThrow<SavedOptionDialog>();
  if (!copy) return {};
  copy->count = popup.optionCount();
  copy->firstOption = popup.firstOption;
  const size_t rows = std::min<size_t>(copy->count - copy->firstOption, OptionPopup::MAX_OPTIONS);
  copy->texts[0] = popup.caption();
  copy->texts[1] = popup.subject();
  copy->texts[2] = popup.body();
  for (unsigned i = 0; i < rows; ++i) copy->texts[3 + i] = popup.optionLabel(copy->firstOption + i);
  size_t bytes = 0;
  for (const auto* s : copy->texts)
    if (s) bytes += strlen(s) + 1;
  copy->storage = makeUniqueNoThrow<char[]>(bytes);
  if (!copy->storage) return {};
  char* at = copy->storage.get();
  for (auto& s : copy->texts) {
    if (!s) continue;
    const size_t n = strlen(s) + 1;
    memcpy(at, s, n);
    s = at;
    at += n;
  }
  return copy;
}

void SavedOptionDialog::paint(GfxRenderer& renderer, int selection, bool hints) const {
  if (hints) paintOptionHints(renderer);
  freeink::ui::InteractionBuffer<1> hits;
  OptionPopup::paintContent<true>(renderer, selection, *this, hits, nullptr);
}

bool OptionPopup::processListRender(GfxRenderer& renderer, const MappedInputManager& input, const void* list) const {
  if (!active.load()) return false;
  const auto* source = renderer.presentationSource();
  if (source && source->owner == list) {
    if (!uiReady) {
      // Prewarm before rebuilding the parent, whose plan borrows resident font pixels.
      const int font = uiScaleSpec().bodyFontId;
      if (caption()) renderer.prewarmFallbackText(font, caption(), EpdFontFamily::BOLD);
      renderer.prewarmFallbackText(
          font,
          [](const void* raw, uint32_t index) -> const char* {
            const auto& popup = *static_cast<const OptionPopup*>(raw);
            if (index == 0) return popup.subject();
            if (index == 1) return popup.body();
            return popup.optionLabel(index - 2);
          },
          this, 2 + optionCount());
    }
    const Rect bounds{};
    struct Update {
      PopupRequest request;
      bool drawn = false;
    } update{{nullptr, bounds, selectedIndex.load(), [](const GfxRenderer& target) { target.displayBuffer(); }, this}};
    source->withPresentationRows(
        [](void* p, PresentationRows& rows) {
          auto& update = *static_cast<Update*>(p);
          update.drawn = rows.popup && rows.popup(rows.owner, update.request);
        },
        &update);
    if (update.drawn) return true;
  }
  return processRender(renderer, input);
}
#endif
