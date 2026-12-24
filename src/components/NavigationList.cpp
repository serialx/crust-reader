#include "NavigationList.h"

#include <Memory.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
using Receipt = ListBandPresentation::Receipt;
using Popup = ListBandPresentation::Popup;
// Rust copies the receipt of a list that it keeps (app/epub/kept_list.rs).
static_assert(sizeof(Receipt) == 52 && offsetof(Receipt, status) == 8 && offsetof(Receipt, pixelDigest) == 24);
static_assert(offsetof(Receipt, commands) == 28 && offsetof(Receipt, popups) == 32);
static_assert(sizeof(HeaderSample) == 14 && sizeof(Popup) == 8);
static_assert(offsetof(Popup, value) == 4 && offsetof(Popup, kind) == 6);
static_assert(static_cast<int>(Popup::Kind::Message) == 1 && static_cast<int>(Popup::Kind::Options) == 3 &&
              static_cast<int>(Popup::Kind::SavedOptions) == 5);

NavigationList::NavigationList(const Kind& kind, GfxRenderer& renderer, const ListBandPresentation::Receipt& receipt)
    : OwnedPresentation(kind), renderer(renderer), receipt(receipt), orientation(renderer.getOrientation()) {
  this->receipt.source = {};
}

bool NavigationList::ownOptions() {
  using Kind = ListBandPresentation::Popup::Kind;
  for (unsigned i = 0; i < std::size(receipt.popups); ++i) {
    auto& p = receipt.popups[i];
    if (p.kind == Kind::Options) {
      options[i] = SavedOptionDialog::capture(*p.options);
      if (!options[i]) return false;
      p.kind = Kind::SavedOptions;
      p.saved = options[i].get();
    } else if (p.kind != Kind::Empty && p.kind != Kind::Message) {
      return false;
    }
  }
  return true;
}

void NavigationList::handoff(GfxRenderer& renderer, NavigationList* next) {
  if (next && !next->ownOptions()) {
    next->release();
    next = nullptr;
  }
  renderer.handoffPresentation(next);
}

bool NavigationList::freeze(const XpUiScene& scene, const XpUiPaint& paint, ListBandPresentation::Freeze freezeResource,
                            DetachedRows& rows) {
  if (scene.command_count != receipt.commands) return false;
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  frame->replay(receipt);
  return frame->prepare(paint, freezeResource, true) && frame->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(frame), nullptr, nullptr, &rows);
}

bool NavigationList::rows(OwnedPresentation* kept, Use use, void* context, DetachedRows* detached, bool) {
  auto& self = static_cast<NavigationList&>(*kept);
  auto& renderer = self.renderer;
  DetachedRows frozen;
  const auto current = renderer.getOrientation();
  renderer.setOrientation(self.orientation);
  const bool ready = static_cast<const Kind*>(self.operations)->rebuild(self, frozen);
  renderer.setOrientation(current);
  if (ready) PresentationSource::deliver(frozen, use, context, detached);
  return ready;
}

// The calls of a Rust owner (app/scene/kept.rs), under the render lock.
extern GfxRenderer renderer;

extern "C" PresentationSource::Replay xp_native_screen_mark() { return OwnedPresentation::mark(); }
extern "C" void xp_native_screen_keep(OwnedPresentation* next) { renderer.handoffPresentation(next); }
extern "C" bool xp_native_screen_release(const OwnedPresentation* screen) { return renderer.releaseKept(screen); }
#endif
