// Show, leave and redraw each screen that Rust keeps after its activity.
#include "receipt.inc"
#include "world.inc"
using Receipt = Shipping::Receipt;
using Kind = Shipping::Popup::Kind;

extern "C" {
void* p32_open_wifi(uint32_t seed, uint8_t popup, void** slot, uint32_t* digest);
void p32_leave_wifi(const void*);
void p32_close_wifi(void*);
uint32_t p32_show_menu(void* slot, int selected, uint8_t popup);
size_t p32_menu_slot();
void p32_leave_menu(const void* commands, uint8_t recorded, int selected);
intptr_t p32_blocks();

uint8_t p32_angle() { return renderer.angle; }
void p32_turn(uint8_t angle) { renderer.angle = static_cast<GfxRenderer::Orientation>(angle); }
}
static uint32_t title = 3;
static int modeRows, turned;
extern "C" uint32_t p32_title() { return title; }
extern "C" void* xp_mode_rows_create() {
  if (!permit()) return nullptr;
  ++modeRows;
  return malloc(1);
}
extern "C" void xp_mode_rows_destroy(void* rows) {
  --modeRows;
  free(rows);
}
extern "C" bool xp_native_simple_current(const void* slot) { return renderer.presentationSource() == slot; }

static int number(uint32_t digest) { return digest % 200 + 1; }
static int liveRows, lastBand;
static const DetachedRows::Operations rowsOf{[](void* raw, int first, int count) {
                                               lastBand = first;
                                               return pictureBand(raw, first, count);
                                             },
                                             [](void* raw) {
                                               --liveRows;
                                               delete static_cast<Picture*>(raw);
                                             }};
// The rows of a list that Rust recorded.
extern "C" bool p32_record(uint32_t digest, uint32_t expected, DetachedRows* out) {
  if (!permit()) return false;
  turned = renderer.angle;
  ++liveRows;
  out->adopt(new Picture{{}, uint8_t(number(digest))}, rowsOf);
  return digest == expected;
}

// One activity with a frame on the panel. Rust owns the receipt of the lists.
struct Activity {
  int kind, seed;
  void* wifi = nullptr;
  std::unique_ptr<uint32_t[]> commands;
  PresentationSource* source = nullptr;
  int shown = 0;

  Activity(int kind, int seed, Kind popup = Kind::Empty) : kind(kind), seed(seed) {
    uint32_t digest;
    void* slot;
    if (kind == 0) {
      wifi = p32_open_wifi(seed, uint8_t(popup), &slot, &digest);
    } else {
      commands.reset(new uint32_t[6 + p32_menu_slot() / 4]{});
      slot = commands.get() + 6;
      digest = p32_show_menu(slot, seed % 5, uint8_t(popup));
    }
    shown = number(digest);
    source = static_cast<PresentationSource*>(slot);
    *source = {slot, ignored};
    xp_native_source_publish(source);
  }
  static bool ignored(void*, PresentationSource::Use, void*, DetachedRows*, bool) { return false; }

  void keep() {
    if (kind == 0) p32_leave_wifi(wifi);
    if (kind == 1) p32_leave_menu(commands.get(), 6, seed % 5);
  }
  // Exit: keep the screen, then forget the live source if it is still displayed.
  void leave() {
    keep();
    if (renderer.presentationSource() == source) renderer.forgetPresentation(source);
  }
  ~Activity() {
    if (wifi) p32_close_wifi(wifi);
    if (commands) memset(commands.get(), 0xdd, 24 + p32_menu_slot());
  }
};
static int pictures;

static PresentationSource list{&list, Activity::ignored};
static int pixel(const PresentationSource* source) {
  int value = -1;
  if (!source) return value;
  source->withPresentationRows(
      [](void* out, PresentationRows& rows) {
        uint8_t lines[2 * residentpanel::maxStride + 1];
        memset(lines, 0xee, sizeof(lines));
        assert(rows.paintRows(lines, 3, 2) && lastBand == 3 && lines[2 * residentpanel::stride()] == 0xee);
        for (int i = 1; i < 2 * residentpanel::stride(); ++i) assert(lines[i] == lines[0]);
        *static_cast<int*>(out) = lines[0];
      },
      &value);
  DetachedRows frozen;
  if (value >= 0) assert(source->captureDetachedRows(frozen) && frozen.prepare() && frozen.band(5, 1)[0] == value);
  frozen.reset();
  // Only a popup may hold rows longer than one visit.
  assert(!liveRows || OwnedPresentation::from(source)->isOverlay());
  return value;
}
static bool popup() {
  const char* text = "Loading";
  return presentTransientPopup(
      renderer, {text, BaseTheme::popupBounds(renderer, text), 0, [](const GfxRenderer&) { ++refreshes; }});
}
static intptr_t idle;
static void reset() {
  xp_native_source_publish(nullptr);
  renderer.handoffPresentation(nullptr);
  // The renderer held the last reference, so every block of the kept screen is free again.
  assert(!renderer.navigationOrigin() && !renderer.displayedSource() && p32_blocks() == idle && !modeRows && !liveRows);
}
static const PresentationSource* kept() { return renderer.navigationOrigin(); }

static void keepAndRelease(int kind) {
  for (int seed = 1; seed < 12; ++seed) {
    int shown;
    {
      Activity activity(kind, seed);
      shown = activity.shown;
      activity.leave();
    }
    // The activity is gone. The kept screen paints the same picture as often as it is asked.
    assert(kept() && renderer.displayedSource() == kept() && OwnedPresentation::from(kept()));
    for (int i = 0; i < 3; ++i) assert(pixel(kept()) == shown);
    xp_native_source_publish(nullptr);
    assert(xp_native_restore_navigation(Activity::ignored) && pixel(renderer.displayedSource()) == shown);
    xp_native_source_publish(&list);
    assert(!kept() && p32_blocks() == idle);
    reset();
  }
}

static void covered(int kind) {
  int shown;
  {
    Activity activity(kind, 5);
    shown = activity.shown;
    activity.leave();
  }
  assert(popup());
  assert(renderer.presentationSource() == kept() && pixel(renderer.displayedSource()) == shown + 1);
  assert(xp_native_restore_navigation(Activity::ignored) && pixel(renderer.displayedSource()) == shown);
  assert(popup());
  xp_native_source_publish(&list);
  assert(!kept());
  reset();
}

// The rows are recorded in the orientation that the list was shown in.
static void turnedList(int kind) {
  int shown;
  renderer.angle = GfxRenderer::Landscape;
  {
    Activity activity(kind, 4);
    shown = activity.shown;
    activity.leave();
  }
  renderer.angle = GfxRenderer::Portrait;
  turned = -1;
  assert(pixel(kept()) == shown && turned == GfxRenderer::Landscape && renderer.angle == GfxRenderer::Portrait);
  reset();
}

// Refuse each allocation of the exit in turn. The screen is kept whole or not at all.
static void refusedKeep(int kind) {
  int refusals = 0;
  for (int index = 0;; ++index) {
    int shown;
    {
      Activity activity(kind, 7);
      shown = activity.shown;
      allocations = 0;
      refuseAt = index;
      activity.leave();
      refuseAt = -1;
      assert(renderer.displayedSource() == kept());
    }
    const bool reached = allocations > index;
    assert(!kept() == reached);
    if (!reached) assert(pixel(kept()) == shown);
    refusals += reached;
    reset();
    if (!reached) break;
  }
  // The Wi-Fi view and the kept screen itself.
  assert(refusals == (kind == 1 ? 1 : 2));
}

// Refuse each allocation of a redraw in turn. The next one succeeds.
static void refusedRedraw(int kind) {
  int shown;
  {
    Activity activity(kind, 8);
    shown = activity.shown;
    activity.leave();
  }
  const auto blocks = p32_blocks();
  int refusals = 0;
  for (int index = 0;; ++index) {
    DetachedRows rows;
    allocations = 0;
    refuseAt = index;
    const bool ready = kept()->captureDetachedRows(rows);
    refuseAt = -1;
    const bool reached = allocations > index;
    assert(ready == !reached && !!rows == ready && p32_blocks() == blocks && !modeRows);
    if (!reached) break;
    ++refusals;
  }
  // The owner of the labels and the commands, where the kept screen makes them. Then the frame.
  assert(refusals == 3 && pixel(kept()) == shown);
  reset();
}

// A translation or a row that changed after the exit gives another picture, which is not lent.
static void changed(int kind) {
  {
    Activity activity(kind, 9);
    activity.leave();
  }
  const auto oldTitle = std::exchange(title, 4);
  assert(pixel(kept()) == -1);
  DetachedRows rows;
  assert(!kept()->captureDetachedRows(rows) && !rows);
  title = oldTitle;
  reset();
}

static void popups(int kind) {
  for (auto popup : {Kind::Message, Kind::Progress, Kind::Options, Kind::SavedOptions, Kind::SavedReaderDialog}) {
    int shown;
    {
      Activity activity(kind, 3, popup);
      shown = activity.shown;
      activity.keep();
      assert(renderer.displayedSource() == kept());
    }
    // Only a message in flash outlives the activity.
    assert(!kept() == (popup != Kind::Message) && pixel(kept()) == (kept() ? shown : -1));
    reset();
  }
}

// Another screen is on the panel when the activity leaves.
static void hidden(int kind) {
  {
    Activity activity(kind, 2);
    xp_native_source_publish(&list);
    activity.leave();
    assert(!kept() && renderer.displayedSource() == &list);
    xp_native_source_publish(nullptr);
    Receipt foreign{};
    if (kind == 0) {
      // A frame that names this visit, but that is not in its storage.
      foreign.source = *activity.source;
      foreign.commands = 5;
      renderer.publishPresentation(&foreign.source);
      p32_leave_wifi(activity.wifi);
    }
    if (kind == 1) {
      // The menu was built but never recorded.
      renderer.publishPresentation(&foreign.source);
      p32_leave_menu(&foreign, 0, 0);
    }
    assert(!kept());
    renderer.publishPresentation(nullptr);
  }
  reset();
}

int main() {
  for (int kind = 0; kind < 2; ++kind) {
    {
      Activity warm(kind, 1);  // The runtime's own first requests.
      renderer.forgetPresentation(warm.source);
    }
    idle = p32_blocks();
    keepAndRelease(kind);
    covered(kind);
    turnedList(kind);
    refusedKeep(kind);
    refusedRedraw(kind);
    changed(kind);
    popups(kind);
    hidden(kind);
  }
  puts("Kept Wi-Fi list and transfer menu: 8 groups each passed");
}
