#include "DictionaryPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
#include <GfxRenderer.h>

#include "components/OptionPopup.h"
#include "components/ReaderActionPresentation.h"
#include "components/ResidentImageFrame.h"

extern GfxRenderer renderer;
extern "C" {
const uint8_t* xp_dictionary_rows_band(DictionaryRows*, int first, int rows);
void xp_dictionary_rows_drop(DictionaryRows*);
bool xp_dictionary_rows_prepare(DictionaryRows*, const XpAppText*);
void xp_dictionary_rows_release_pixels(DictionaryRows*);
}

namespace {
struct Publication {
  const void* owner;
  CaptureDictionary capture;
  DictionarySample sample;
  ReaderActionLabels labels;
  const OptionPopup* options = nullptr;
  int selection = 0;
  // A request must capture the unwrapped dictionary exactly once, even
  // when replacing an older dialog. It never borrows the displayed pixels.
  PresentationSource optionSource{this, lendOptions};
  static bool lendOptions(void* owner, PresentationSource::Use use, void* context, DetachedRows*, bool) {
    PresentationRows request{owner, nullptr, submit};
    use(context, request);
    return true;
  }
  static bool submit(void*, const PopupRequest&);

  static bool capturePage(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto& self = *static_cast<Publication*>(p);
    XpAppText firstPage{};
    auto* page = self.capture(self.owner, &self.sample, repeat, &firstPage);
    if (!page) return false;
    static constexpr DetachedRows::Operations once{
        [](void* p, int y, int rows) { return xp_dictionary_rows_band(static_cast<DictionaryRows*>(p), y, rows); },
        [](void* p) { xp_dictionary_rows_drop(static_cast<DictionaryRows*>(p)); }};
    static constexpr DetachedRows::Operations twice{
        once.band, once.release,
        [](void* p) { return xp_dictionary_rows_prepare(static_cast<DictionaryRows*>(p), nullptr); },
        [](void* p) { xp_dictionary_rows_release_pixels(static_cast<DictionaryRows*>(p)); }};
    DetachedRows captured;
    captured.adopt(page, repeat ? twice : once);
    // The model and its packed page are still locked until the first preparation returns.
    if (!xp_dictionary_rows_prepare(page, &firstPage)) return false;
    if (self.options && !self.options->wrapRows(captured, self.selection, repeat)) return false;
    PresentationSource::deliver(captured, use, context, detached);
    return true;
  }

  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto remember = [](void* p, const ReaderActionLabels& labels) {
      static_cast<Publication*>(p)->labels = labels;
      return true;
    };
    return ReaderActionPresentation::replay(renderer, {p, replay}, capturePage, static_cast<Publication*>(p)->labels,
                                            remember, use, context, detached, repeat);
  }
};
static_assert(sizeof(Publication) <= 2 * sizeof(XpUiCommand));
static_assert(alignof(Publication) <= alignof(XpUiCommand));
// Only the selector and its retained definition may supply this underlay.
// The identity is the address of their reserved publication storage.
Publication* current(const void* selection, const void* definition) {
  const auto* source = renderer.presentationSource();
  if (!source || (source->owner != selection && source->owner != definition)) return nullptr;
  return static_cast<Publication*>(source->owner);
}
}  // namespace

void forgetDictionaryOptions(const void* definition, const OptionPopup& options) {
  if (auto* page = current(nullptr, definition); page && page->options == &options)
    renderer.forgetDirectPresentation(page);
}

const PresentationSource* dictionaryOptionSource(const void* selection, const void* definition) {
  auto* page = current(selection, definition);
  return page && renderer.displayedSource() == renderer.presentationSource() ? &page->optionSource : nullptr;
}

bool Publication::submit(void* raw, const PopupRequest& request) {
  const auto& options = *request.options;
  auto* page = static_cast<Publication*>(raw);
  const auto replay = renderer.displayedSource()->replay;
  const auto* prior = page->options;
  const int previous = page->selection;
  page->options = &options;
  page->selection = request.progress;
  DetachedRows rows;
  if (!page->labels.messages[0] && Publication::capturePage(page, nullptr, nullptr, &rows, false)) {
    ResidentImageFrame frame(
        renderer,
        [](void* p, const XpGlyphTarget& band, uint8_t) {
          const auto* data = static_cast<DetachedRows*>(p)->band(band.originY, band.rows);
          if (!data) return false;
          memcpy(band.buffer, data, band.bufferLen);
          return true;
        },
        &rows);
    if (frame.install(display.isInverted())) {
      options.publishGeometry();
      request.refresh(renderer);
      renderer.publishPresentation(page, replay);
      return true;
    }
  }
  page->options = prior;
  page->selection = previous;
  return false;
}

// The completed child's command slots are idle until its next render under the lock.
extern "C" void xp_native_dictionary_publish(void* storage, const void* owner, CaptureDictionary capture,
                                             const DictionarySample* sample, bool inlineActions) {
  auto* publication = new (storage) Publication{owner, capture, sample ? *sample : DictionarySample{}, {}};
  // The transient lookup notice uses inline actions. Other pages share the common popup owner.
  renderer.publishPresentation(publication, inlineActions ? Publication::replay : Publication::capturePage);
}
#endif
