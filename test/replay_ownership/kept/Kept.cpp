// Keep, release and cover a screen of each kind of owner.
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_app.h>
#include <xp_ffi.h>
#include <xp_ui.h>
#undef NDEBUG
#include <algorithm>
#include <cassert>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <optional>
#include <random>

// Every allocation of the shipping text is a nothrow new. The countdown refuses one of them.
static int refuseAt = -1, allocations = 0;
extern "C" bool permit() { return allocations++ != refuseAt; }
void* operator new(size_t size, const std::nothrow_t&) noexcept { return permit() ? malloc(size) : nullptr; }
void* operator new[](size_t size, const std::nothrow_t&) noexcept { return permit() ? malloc(size) : nullptr; }
void* operator new(size_t size) { return malloc(size); }
void operator delete(void* p) noexcept { free(p); }
void operator delete[](void* p) noexcept { free(p); }
void operator delete(void* p, size_t) noexcept { free(p); }
void operator delete[](void* p, size_t) noexcept { free(p); }

struct Rect {
  int x = 0, y = 0, width = 0, height = 0;
};
struct FontCacheManager {
  int released = 0;
  void releaseSdFontCaches() { ++released; }
} fonts;
static int refreshes, liveOrigins;
static bool installs = true;
class GfxRenderer {
 public:
  enum Orientation { Portrait, Landscape };
  mutable const PresentationSource* lastSource = nullptr;
  mutable PresentationSource directSource{};
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable Orientation angle = Portrait;
#include "publication.inc"
  Orientation getOrientation() const { return angle; }
  void setOrientation(Orientation value) { angle = value; }
  FontCacheManager* getFontCacheManager() const { return &fonts; }
  void displayBuffer() const { ++refreshes; }
} renderer;
struct {
  bool isInverted() const { return false; }
} display;
struct BaseTheme {
  static Rect popupBounds(GfxRenderer&, const char* text) { return {0, 0, int(strlen(text)), 20}; }
};
static bool esp_ptr_in_drom(const void*) { return false; }

// A picture is one number per byte. A popup adds one for each message.
struct Picture {
  uint8_t pixels[residentpanel::maxStride * DetachedRows::bandHeight]{};
  uint8_t number;
};
static const uint8_t* pictureBand(void* raw, int, int count) {
  auto& picture = *static_cast<Picture*>(raw);
  memset(picture.pixels, picture.number, count * residentpanel::stride());
  return picture.pixels;
}
static GfxRenderer::Orientation expectedAngle = GfxRenderer::Portrait;
static bool paints = true;
extern "C" bool lend(uint32_t number, PresentationSource::Use use, void* context, DetachedRows* out) {
  if (!paints) return false;
  static constexpr DetachedRows::Operations ops{pictureBand, [](void* p) { delete static_cast<Picture*>(p); }};
  DetachedRows rows;
  rows.adopt(new Picture{{}, uint8_t(number)}, ops);
  PresentationSource::deliver(rows, use, context, out);
  return true;
}

struct SavedOptionDialog {
  static std::unique_ptr<SavedOptionDialog> capture(const OptionPopup&) {
    return makeUniqueNoThrow<SavedOptionDialog>();
  }
};
struct ListBandPresentation {
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  struct Popup {
    enum class Kind : uint8_t { Empty, Message, Progress, Options, ReaderDialog, SavedOptions };
    union {
      const char* message = nullptr;
      const OptionPopup* options;
      const Rect* progressBounds;
      const SavedOptionDialog* saved;
    };
    int16_t value = INT16_MIN;
    Kind kind = Kind::Empty;
  };
  struct Receipt {
    PresentationSource source{};
    Popup popups[2];
    uint16_t commands = 0;
  };
  Picture picture{};
  bool (*paint)(void*, const XpGlyphTarget&) = nullptr;
  void* owner = nullptr;
  unsigned messages = 0;
  ListBandPresentation(GfxRenderer&, const XpUiScene&) {}
  void replay(const Receipt&) {}
  bool prepare(const XpUiPaint&, Freeze, bool) { return true; }
  bool reproducesOriginal() const { return true; }
  static bool deliver(std::unique_ptr<ListBandPresentation>, PresentationSource::Use, void*, DetachedRows*) {
    return false;
  }
  void accountUnderlay(size_t) {}
  bool prepareRaster(bool (*callback)(void*, const XpGlyphTarget&), void* context, void*, uint8_t*) {
    paint = callback;
    owner = context;
    return true;
  }
  bool prepareMessages(const Popup*, unsigned count) {
    messages = count;
    return true;
  }
  const uint8_t* preparedBand(int first, int rows) {
    XpGlyphTarget band{};
    band.buffer = picture.pixels;
    band.bufferLen = rows * residentpanel::stride();
    band.originY = first;
    band.rows = rows;
    if (!paint(owner, band)) return nullptr;
    for (size_t i = 0; i < band.bufferLen; ++i) picture.pixels[i] += messages;
    return picture.pixels;
  }
  bool install(bool) { return installs; }
  uint8_t* redrawRasterStrip() { return picture.pixels; }
  size_t planBytes() const { return 0; }
};
struct ResidentImageFrame {
  bool (*paint)(void*, const XpGlyphTarget&, uint8_t);
  void* context;
  ResidentImageFrame(GfxRenderer&, decltype(paint) paint, void* context) : paint(paint), context(context) {}
  bool install(bool) {
    Picture picture{};
    XpGlyphTarget band{};
    band.buffer = picture.pixels;
    band.rows = 1;
    return installs && paint(context, band, 0);
  }
};
#include "leaves.inc"
#include "list.inc"
#include "popup.inc"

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
  auto* layer = PopupPresentation::current(renderer);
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
  assert(kept.dead() && !after.dead() && PopupPresentation::current(renderer));
  assert(pixel(renderer.displayedSource()) == int(after.number) + 2);
  installs = false;
  assert(!xp_native_restore_navigation(ignored) && PopupPresentation::current(renderer));
  installs = true;
  assert(xp_native_restore_navigation(ignored) && !PopupPresentation::current(renderer));
  assert(pixel(renderer.displayedSource()) == int(after.number));
  // A white notice drops the picture below, but the kept screen can come back.
  assert(popup());
  xp_native_book_index_complete();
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
  assert(!cover || PopupPresentation::current(renderer));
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
  assert(refusals == 3);  // The popup, its messages and its text.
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
    for (bool second : {false, true}) {
      wrongOwner(rust, second);
      covered(rust, second);
      refusedOwner(rust, second);
      refusedPopup(rust, second);
    }
  }
  refusedOptions();
  turned();
  orders();
  puts("Kept screens of C++ and Rust: 9 groups passed");
}
