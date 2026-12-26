// Keep, release and cover a screen of each kind of owner.
#include "Harness.h"

// Each number is one screen. The maps outlive it, so a missing or second destruction shows.
static std::map<uint32_t, int> destroyed;
static int takes;
extern "C" void taken() { ++takes; }
extern "C" void gone(uint32_t number) {
  assert(++destroyed[number] == 1);
  --liveOrigins;
}

class NativeOrigin final : public NavigationList {
  const uint32_t number;

 public:
  NativeOrigin(uint32_t number, const ListBandPresentation::Receipt& receipt)
      : NavigationList(KIND, ::renderer, receipt), number(number) {
    taken();
  }
  ~NativeOrigin() { gone(number); }

 private:
  static bool rebuild(NavigationList& kept, DetachedRows& rows) {
    auto& self = static_cast<NativeOrigin&>(kept);
    assert(self.renderer.angle == expectedAngle);
    return lend(self.number, nullptr, nullptr, &rows);
  }
  static constexpr Kind KIND = kindOf<NativeOrigin>(rebuild);
};

struct Handle;
extern "C" {
Handle* rust_open(uint32_t number);
const PresentationSource* rust_source(const Handle*);
void rust_keep(const Handle*);
bool rust_release(const Handle*);
void rust_close(Handle*);
bool ignored(void*, PresentationSource::Use, void*, DetachedRows*, bool) { return false; }
}

// The owner's side of one screen. Its handle holds one reference until close.
struct Screen {
  bool rust;
  uint32_t number;
  NativeOrigin* native = nullptr;
  Handle* handle = nullptr;
  Screen(bool rust, uint32_t number) : rust(rust), number(number) {}
  bool open() {
    if (rust)
      handle = rust_open(number);
    else
      native = new (std::nothrow) NativeOrigin(number, {});
    liveOrigins += native || handle;
    return native || handle;
  }
  const PresentationSource* source() const { return rust ? rust_source(handle) : native; }
  void keep() {
    if (rust) return rust_keep(handle);
    if (native) native->retain();
    NavigationList::handoff(renderer, native);
  }
  bool release() const { return rust ? rust_release(handle) : renderer.releaseKept(native); }
  void close() {
    if (rust && handle) rust_close(handle);
    if (!rust && native) native->release();
    handle = nullptr;
    native = nullptr;
  }
  bool dead() const { return destroyed[number]; }
};
static uint32_t numbers = 0;
static uint32_t next() { return ++numbers % 200 + 1; }

static PresentationSource list{&list, ignored}, other{&other, ignored};
static int pixel(const PresentationSource* source) {
  int value = -1;
  if (!source) return value;
  source->withPresentationRows(
      [](void* out, PresentationRows& rows) {
        uint8_t line[residentpanel::maxStride]{};
        assert(rows.paintRows(line, 3, 1));
        for (int i = 1; i < residentpanel::stride(); ++i) assert(line[i] == line[0]);
        *static_cast<int*>(out) = line[0];
      },
      &value);
  DetachedRows frozen;
  if (value >= 0) assert(source->captureDetachedRows(frozen) && frozen.prepare() && frozen.band(5, 1)[0] == value);
  return value;
}
static bool popup(const char* text = "Loading") {
  const Rect bounds = BaseTheme::popupBounds(renderer, text);
  return presentTransientPopup(renderer, {text, bounds, 0, [](const GfxRenderer&) { ++refreshes; }});
}
static void reset() {
  xp_native_source_publish(nullptr);
  renderer.handoffPresentation(nullptr);
  assert(!liveOrigins && !renderer.navigationOrigin() && !renderer.displayedSource());
  destroyed.clear();
}

static void keepAndRelease(bool rust) {
  Screen kept(rust, next());
  xp_native_source_publish(&list);
  assert(kept.open());
  kept.keep();
  kept.close();  // The activity is gone. The renderer holds the screen.
  assert(!kept.dead() && renderer.navigationOrigin() && renderer.presentationSource() == renderer.navigationOrigin());
  assert(OwnedPresentation::from(renderer.displayedSource()) && pixel(renderer.displayedSource()) == int(kept.number));
  xp_native_source_publish(nullptr);  // A cleared canvas keeps it for a failed first page.
  assert(!kept.dead() && xp_native_restore_navigation(ignored));
  assert(renderer.displayedSource() == renderer.navigationOrigin());
  xp_native_source_publish(&other);
  assert(kept.dead() && !renderer.navigationOrigin());

  Screen early(rust, next());
  assert(early.open());
  early.keep();
  assert(early.release() && !renderer.navigationOrigin());
  // It is still on the panel, and a second release does nothing.
  assert(!early.release() && renderer.displayedSource() == early.source());
  xp_native_source_publish(&list);
  assert(!early.dead() && !early.release());  // The owner's own reference.
  early.close();
  assert(early.dead());
  reset();
}

static void wrongOwner(bool rust, bool strangerRust) {
  Screen kept(rust, next()), stranger(strangerRust, next());
  assert(kept.open() && stranger.open());
  assert(!stranger.release() && !renderer.releaseKept(nullptr));
  kept.keep();
  assert(!stranger.release() && !renderer.releaseKept(nullptr));
  assert(renderer.navigationOrigin() == kept.source() && !kept.dead() && !stranger.dead());
  // The next kept screen ends the first hold. The late release of the first owner misses it.
  stranger.keep();
  assert(!kept.release() && renderer.navigationOrigin() == stranger.source());
  kept.close();
  assert(kept.dead() && !stranger.dead());
  assert(stranger.release());
  stranger.close();
  reset();
}

static void covered(bool rust, bool nextRust) {
  Screen kept(rust, next()), after(nextRust, next());
  assert(kept.open() && after.open());
  kept.keep();
  assert(popup());
  // The popup recognises the screen, holds it, and shows its pixels below the message.
  auto* layer = shownPopup();
  assert(layer && layer->root() == kept.source() && renderer.presentationSource() == kept.source());
  assert(renderer.navigationOrigin() == kept.source());
  assert(pixel(renderer.displayedSource()) == int(kept.number) + 1);
  assert(popup("A longer message"));  // Covers the first message.
  assert(pixel(renderer.displayedSource()) == int(kept.number) + 1);
  assert(popup("Short"));
  assert(pixel(renderer.displayedSource()) == int(kept.number) + 2);
  assert(kept.release());
  kept.close();
  assert(!kept.dead() && pixel(renderer.displayedSource()) == int(kept.number) + 2);
  // The next kept screen moves below the same popup.
  after.keep();
  after.close();
  assert(kept.dead() && !after.dead() && shownPopup());
  assert(pixel(renderer.displayedSource()) == int(after.number) + 2);
  installs = false;
  assert(!xp_native_restore_navigation(ignored) && shownPopup());
  installs = true;
  assert(xp_native_restore_navigation(ignored) && !shownPopup());
  assert(pixel(renderer.displayedSource()) == int(after.number));
  // A white notice drops the picture below, but the kept screen can come back.
  assert(popup());
  layer_clear();
  assert(popup() && pixel(renderer.displayedSource()) == 0x100 % 256);
  assert(xp_native_restore_navigation(ignored) && pixel(renderer.displayedSource()) == int(after.number));
  xp_native_source_publish(&list);
  assert(after.dead());
  reset();
}

static void refusedOwner(bool rust, bool cover) {
  Screen kept(rust, next()), refused(rust, next());
  assert(kept.open());
  kept.keep();
  kept.close();
  if (cover) assert(popup());
  const int before = takes;
  refuseAt = 0;
  allocations = 0;
  assert(!refused.open());
  refuseAt = -1;
  // The refusal takes nothing from the activity and leaves the shown screen alone.
  assert(takes == before && !kept.dead() && renderer.navigationOrigin());
  assert(pixel(renderer.displayedSource()) == int(kept.number) + cover);
  refused.keep();  // No screen to keep: the old one goes too, and a popup lies on white.
  assert(kept.dead() && !renderer.navigationOrigin() && !renderer.presentationSource());
  assert(!cover || shownPopup());
  assert(!xp_native_restore_navigation(ignored));
  reset();
}

// Refuse each allocation of a popup in turn, over a kept screen with and without a popup on it.
static void refusedPopup(bool rust, bool cover) {
  int refusals = 0;
  for (int index = 0;; ++index) {
    Screen kept(rust, next());
    assert(kept.open());
    kept.keep();
    kept.close();
    if (cover) assert(popup("First and long"));
    const auto* shown = renderer.displayedSource();
    const int count = refreshes, old = pixel(shown), cleaned = fonts.released;
    allocations = 0;
    refuseAt = index;
    const bool drawn = popup();
    const bool reached = allocations > index;
    refuseAt = -1;
    assert(!kept.dead() && renderer.navigationOrigin());
    if (!drawn) {
      ++refusals;
      assert(refreshes == count && renderer.displayedSource() == shown && pixel(shown) == old);
    } else {
      // A refused capture has one second try, after the fonts have given their memory back.
      assert(refreshes == count + 1 && fonts.released == cleaned + reached);
      assert(pixel(renderer.displayedSource()) == int(kept.number) + 1 + cover);
    }
    assert(xp_native_restore_navigation(ignored) && pixel(renderer.displayedSource()) == int(kept.number));
    xp_native_source_publish(&list);
    assert(kept.dead());
    reset();
    if (!reached) break;
  }
  assert(refusals == 2);  // The popup, and its labels with their text.
}

static void refusedOptions() {
  const auto* options = reinterpret_cast<const OptionPopup*>(&list);
  ListBandPresentation::Receipt receipt{};
  receipt.popups[1].options = options;
  receipt.popups[1].kind = ListBandPresentation::Popup::Kind::Options;
  for (bool allowed : {false, true}) {
    const uint32_t number = next();
    ++liveOrigins;
    auto* origin = new (std::nothrow) NativeOrigin(number, receipt);
    allocations = 0;
    refuseAt = allowed ? -1 : 0;
    NavigationList::handoff(renderer, origin);
    refuseAt = -1;
    assert(!destroyed[number] == allowed && !!renderer.navigationOrigin() == allowed);
    reset();
  }
}

// The visitor replaces the screen that it reads.
static void reentrant(bool rust) {
  Screen kept(rust, next());
  assert(kept.open());
  kept.keep();
  kept.close();
  renderer.displayedSource()->withPresentationRows(
      [](void* raw, PresentationRows& rows) {
        const auto& screen = *static_cast<Screen*>(raw);
        xp_native_source_publish(&other);
        assert(!screen.dead() && !renderer.navigationOrigin());
        uint8_t line[residentpanel::maxStride]{};
        assert(rows.paintRows(line, 0, 1) && line[0] == screen.number);
      },
      &kept);
  assert(kept.dead());
  reset();
}

// The activity, the visitor and a detached copy can all have different lifetimes.
static void replacedDuringCopy(bool rust, bool nextRust) {
  Screen first(rust, next()), second(nextRust, next());
  assert(first.open() && second.open());
  first.keep();
  DetachedRows before;
  assert(first.source()->captureDetachedRows(before));
  struct Visit {
    Screen& first;
    Screen& second;
    DetachedRows& copy;
  } visit{first, second, before};
  assert(first.source()->withPresentationRows(
      [](void* context, PresentationRows& oldRows) {
        auto& v = *static_cast<Visit*>(context);
        const auto* old = v.first.source();
        v.second.keep();
        v.first.close();
        assert(!v.first.dead());
        renderer.forgetPresentation(old);
        assert(renderer.displayedSource() == v.second.source());
        assert(v.copy.prepare());
        // A nested visitor cancels the new screen. The outer rows must survive.
        assert(v.second.source()->withPresentationRows(
            [](void* context, PresentationRows& newRows) {
              auto& v = *static_cast<Visit*>(context);
              renderer.forgetPresentation(v.second.source());
              assert(v.second.release());
              v.second.close();
              uint8_t bytes[residentpanel::maxStride]{};
              assert(!v.second.dead() && newRows.paintRows(bytes, 4, 1));
              assert(bytes[0] == v.second.number);
            },
            context));
        assert(v.second.dead() && !v.first.dead() && !renderer.displayedSource());
        uint8_t bytes[2 * residentpanel::maxStride]{};
        assert(oldRows.paintRows(bytes, 5, 2));
        assert(!memcmp(bytes, v.copy.band(5, 2), 2 * residentpanel::stride()));
      },
      &visit));
  assert(first.dead() && !liveOrigins);
  xp_native_source_publish(&other);
  DetachedRows after(std::move(before));
  assert(!before && after.band(0, 1)[0] == first.number);
  after.reset();
  assert(renderer.displayedSource() == &other);
  reset();
}

static void stalePopup(bool rust) {
  Screen screen(rust, next());
  assert(screen.open());
  screen.keep();
  assert(popup());
  auto* stale = OwnedPresentation::from(renderer.displayedSource());
  assert(stale && stale->isOverlay());
  stale->retain();
  layer_clear();
  assert(popup());
  DetachedRows white;
  assert(renderer.displayedSource()->captureDetachedRows(white));
  xp_native_source_publish(&other);
  renderer.forgetPresentation(stale);
  stale->release();
  screen.close();
  assert(!screen.dead() && white.prepare());
  assert(white.band(0, 1)[0] == 0);  // White plus one message in the synthetic painter.
  white.reset();
  assert(screen.dead());
  assert(renderer.displayedSource() == &other);
  reset();
}

static void turned() {
  Screen kept(false, next());
  renderer.angle = expectedAngle = GfxRenderer::Landscape;
  assert(kept.open());
  kept.keep();
  kept.close();
  renderer.angle = GfxRenderer::Portrait;
  assert(pixel(renderer.displayedSource()) == int(kept.number) && renderer.angle == GfxRenderer::Portrait);
  expectedAngle = GfxRenderer::Portrait;
  reset();
}

// Random orders of both kinds against the simplest model.
static void orders() {
  std::mt19937 random(33);
  std::optional<Screen> owners[4];
  int kept = 0, root = 0;  // Numbers. Zero is none, -1 is an ordinary list.
  for (int step = 0; step < 60000; ++step) {
    auto& owner = owners[random() % 4];
    switch (random() % 8) {
      case 0:
        if (owner) {
          owner->close();
          owner.reset();
        } else {
          uint32_t number = next();
          while (destroyed.count(number) ||
                 std::any_of(owners, owners + 4, [&](auto& o) { return o && o->number == number; }) ||
                 int(number) == kept || int(number) == root)
            number = next();
          owner.emplace(random() % 2, number);
          assert(owner->open());
        }
        break;
      case 1:
      case 2:
        if (!owner) break;
        owner->keep();
        kept = root = owner->number;
        break;
      case 3:
        if (owner) assert(owner->release() == (kept == int(owner->number)));
        if (owner && kept == int(owner->number)) kept = 0;
        break;
      case 4:
        xp_native_source_publish(&list);
        kept = 0;
        root = -1;
        break;
      case 5:
        xp_native_source_publish(nullptr);
        root = 0;
        break;
      case 6:
        // An ordinary list cannot lend its picture here, so a popup over it lies on white.
        if (random() % 4 || root <= 0) break;
        assert(popup(random() % 2 ? "Loading" : "A longer message"));
        break;
      default:
        if (!kept) break;
        assert(xp_native_restore_navigation(ignored));
        root = kept;
        break;
    }
    const auto* origin = renderer.navigationOrigin();
    assert(!origin == !kept && (!kept || pixel(origin) == kept));
    const auto* below = renderer.presentationSource();
    assert(root < 0 ? below == &list : !below == !root && (!root || pixel(below) == root));
    int live = 0;
    for (auto& o : owners) live += !!o;
    const auto owned = [&](int number) {
      return number <= 0 || std::any_of(owners, owners + 4, [&](auto& o) { return o && int(o->number) == number; });
    };
    live += !owned(kept);
    live += root != kept && !owned(root);
    assert(liveOrigins == live);
    if (destroyed.size() > 100) destroyed.clear();
  }
  for (auto& owner : owners)
    if (owner) owner->close();
  reset();
}

int main() {
  for (bool rust : {false, true}) {
    keepAndRelease(rust);
    reentrant(rust);
    stalePopup(rust);
    for (bool second : {false, true}) {
      replacedDuringCopy(rust, second);
      wrongOwner(rust, second);
      covered(rust, second);
      refusedOwner(rust, second);
      refusedPopup(rust, second);
    }
  }
  refusedOptions();
  turned();
  orders();
  puts("Kept screens of C++ and Rust: 11 groups passed");
}
