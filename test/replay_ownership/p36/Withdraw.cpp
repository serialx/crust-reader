#include <PresentationSource.h>
#include <xp_ui.h>

#include <cassert>
#include <cstdio>
#include <new>

class GfxRenderer {
 public:
  mutable const PresentationSource* lastSource = nullptr;
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable PresentationSource directSource{};
#include "renderer.inc"
} renderer;
#include "native.inc"
extern "C" void leave(uint32_t screen, const void* owner);

static_assert(sizeof(XpUiCommand) == 32);
static bool replay(void*, PresentationSource::Use, void*, DetachedRows*, bool) { return false; }
struct Popup : OwnedPresentation {
  static constexpr Operations table{[](OwnedPresentation*, Use, void*, DetachedRows*, bool) { return false; },
                                    destroy<Popup>};
  static inline int live = 0;
  explicit Popup(const PresentationSource* below) : OwnedPresentation(table, below) { ++live; }
  ~Popup() { --live; }
};

struct Activity {
  void* before[4]{};
  alignas(PresentationSource) void* record[16]{};
  PresentationSource* publish() {
    auto* source = new (record) PresentationSource{this, replay};
    xp_native_source_publish(source);
    return source;
  }
};

static void check(uint32_t screen) {
  // The next popup must not find the record of a closed screen.
  auto* activity = new Activity;
  auto* source = activity->publish();
  assert(renderer.presentationSource() == source);
  leave(screen, activity);
  assert(!renderer.presentationSource() && !renderer.displayedSource());

  // A popup above the record goes with it.
  source = activity->publish();
  auto* popup = new Popup(source);
  xp_native_source_publish(popup);
  popup->release();
  assert(renderer.presentationSource() == source && Popup::live == 1);
  leave(screen, activity);
  assert(!renderer.displayedSource() && !Popup::live);

  // Another screen stays, also the one that the renderer keeps itself.
  Activity next;
  auto* other = next.publish();
  leave(screen, activity);
  assert(renderer.displayedSource() == other);
  renderer.publishPresentation(&next, replay);
  leave(screen, activity);
  assert(renderer.displayedSource() == &renderer.directSource);
  xp_native_source_publish(nullptr);
  delete activity;
}

int main() {
  for (uint32_t screen = 0; screen < 4; ++screen) check(screen);
  puts("Four screens end their shown record");
}
