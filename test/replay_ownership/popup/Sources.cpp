// The shipping popup layer above each kind of source that can be on the panel.
//
// A live native list gives its frame away, so the popup is recorded after the list route has returned.
// The other three keep their frame and must get the request itself, once, while their rows are lent:
// the image viewer (the shipping native frame above an image), a book page and the Rust list. The last two are
// doubles that read the request as render/actions.rs and list/layered.rs read it.
#define VIEWER_PASSES
#define POPUP_WIDGET
#include <functional>

class GfxRenderer;
class OptionPopup {
 public:
  static constexpr uint32_t MARK = 0x4f505431;
  uint32_t mark = MARK, key = 7;
  static inline int geometries = 0;
  void paintFrozenDialog(GfxRenderer&, int) const { __builtin_trap(); }
  void publishGeometry() const { ++geometries; }
};
#include "World.h"

GfxRenderer renderer;

// Every block counts, and one request after another can be refused.
static int refuseAt = -1, allocations = 0, live = 0;
extern "C" bool permit() { return allocations++ != refuseAt; }
extern "C" void count(int32_t blocks) { live += blocks; }
static void* take(size_t bytes) {
  ++live;
  void* data = std::malloc(bytes);
  memset(data, 0xa5, bytes);
  return data;
}
void* operator new(size_t bytes, const std::nothrow_t&) noexcept { return permit() ? take(bytes) : nullptr; }
void* operator new[](size_t bytes, const std::nothrow_t&) noexcept { return permit() ? take(bytes) : nullptr; }
void* operator new(size_t bytes) { return take(bytes); }
void* operator new[](size_t bytes) { return take(bytes); }
void operator delete(void* data) noexcept {
  live -= data != nullptr;
  std::free(data);
}
void operator delete(void* data, size_t) noexcept { operator delete(data); }
void operator delete[](void* data) noexcept { operator delete(data); }
void operator delete[](void* data, size_t) noexcept { operator delete(data); }

using Label = std::pair<const char*, int>;  // INT16_MIN draws no bar.
static constexpr int NO_BAR = INT16_MIN;
static char ram[32];
// The literals of this file. Every other text is in RAM, also the copies of the layer.
static const char* flash[16];
bool esp_ptr_in_drom(const char* text) {
  return std::find(std::begin(flash), std::end(flash), text) != std::end(flash);
}

// The panel after its last refresh, and what the refresh did.
static uint8_t panel[residentpanel::maxStride * 528];
static int refreshes, abandoned, logs, locks, unlocks, depth, drawDepth;
static bool held = true, lockable = true;
static std::string lastLog;
static void upload(const GfxRenderer& target) {
  CHECK(&target == &renderer && display.source);
  renderer.publishPresentation(nullptr);
  auto* s = display.source;
  const int height = residentpanel::height(), stride = residentpanel::stride();
  for (int y = residentpanel::first(); y >= 0; y -= residentpanel::bandRows) {
    const int rows = std::min(residentpanel::bandRows, height - y);
    CHECK(s->paint(s->ctx, s->scratch, y, rows) == XP_DISPLAY_OK);
    memcpy(panel + y * stride, s->scratch, rows * stride);
  }
  ++refreshes;
}

extern "C" {
void xp_native_source_publish(const PresentationSource* source) { renderer.publishPresentation(source); }
const PresentationSource* xp_native_sleep_displayed() { return renderer.displayedSource(); }
bool xp_native_screen_replace_pending(XpDisplaySource* source) { return display.setResidentTextSource(source, true); }
PresentationSource::Replay xp_native_screen_mark() { return OwnedPresentation::mark(); }
void xp_native_screen_keep(OwnedPresentation* next) { renderer.handoffPresentation(next); }
bool xp_native_screen_release(const OwnedPresentation* screen) { return renderer.releaseKept(screen); }
void freeink_x3_abandon_band() { ++abandoned; }
void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
void layer_clear();
uint8_t layer_above(const PresentationSource*, const PopupRequest*);  // 0 drawn, 1 unsupported, 2 refused
void layer_visit(const PresentationSource*, PresentationSource::Use, void*);
bool xp_popup_submit(const PopupRequest*, const PresentationSource*, bool canvas);
}

extern "C" {
void layer_draw(XpUiPlan* plan, uint8_t kind, const void* data, int16_t value) {
  using Kind = ListBandPresentation::Popup::Kind;
  drawDepth = depth;
  renderer.plan = plan;
  switch (Kind(kind)) {
    case Kind::Message: {
      const auto* text = static_cast<const char*>(data);
      const auto box = BaseTheme::popupBounds(renderer, text);
      BaseTheme::paintPopup(renderer, text, box);
      if (value != NO_BAR) BaseTheme::paintPopupProgress(renderer, box, value);
      break;
    }
    case Kind::Progress:
      plan->draw('B', static_cast<const Rect*>(data)->width);
      BaseTheme::paintPopupProgress(renderer, *static_cast<const Rect*>(data), value);
      break;
    case Kind::Options:
      CHECK(static_cast<const OptionPopup*>(data)->mark == OptionPopup::MARK);
      plan->draw('O', static_cast<const OptionPopup*>(data)->key);
      plan->draw('S', value);
      break;
    default:
      CHECK(false);
  }
  renderer.plan = nullptr;
}
bool layer_flash(const char* text) { return esp_ptr_in_drom(text); }
void layer_bounds(const char* text, int32_t* out) {
  const auto box = BaseTheme::popupBounds(renderer, text);
  out[0] = box.x, out[1] = box.y, out[2] = box.width, out[3] = box.height;
}
void layer_target(XpGlyphTarget* out) {
  XpPageTarget page;
  renderer.pageTarget(page, false);
  *out = page.glyphs;
}
void layer_turn(uint8_t orientation) { script.orientation = orientation; }
bool layer_inverted() { return script.inverted; }
uint32_t layer_generation() { return fontTableGeneration; }
void layer_release_fonts() {}
void layer_detach(void* source) {
  CHECK(!source);
  display.setResidentTextSource(nullptr);
}
void layer_log(const char* text, size_t length) {
  ++logs;
  lastLog.assign(text, length);
}
int32_t layer_held() { return held; }
void* layer_lock() { return lockable ? (++locks, &locks) : nullptr; }
void layer_unlock(void* token) {
  CHECK(token == &locks);
  ++unlocks;
}
void* layer_renderer() { return &renderer; }
}

// The picture of a screen is one byte. Each popup changes it, and the order counts.
static uint8_t drawn(const std::function<void(XpUiPlan*)>& record, uint8_t below) {
  XpUiPlan plan;
  record(&plan);
  return below * 31 + plan.drawn;
}
static uint8_t over(uint8_t below, std::initializer_list<Label> labels) {
  const int before = drawDepth;
  for (const auto& [text, value] : labels)
    below = drawn([&](XpUiPlan* plan) { layer_draw(plan, 1, text, value); }, below);
  drawDepth = before;
  return below;
}

enum Kind { NATIVE, VIEWER, PAGE, LAYERED };
static const char* const names[] = {"native list", "image viewer", "book page", "Rust list"};
static const OptionPopup widget;
// The request that the caller sent. A source that gets another one stops the test.
static const PopupRequest* sent;
static int requests;

struct Screen {
  Kind kind;
  uint8_t base = 0;
  ListBandPresentation::Receipt receipt{};
  bool supported = true, refuses = false;
  std::vector<Label> labels;  // Of the two doubles.
  int choice = -1;

  explicit Screen(Kind kind) : kind(kind) {
    receipt.source = {this, replay};
    if (kind == NATIVE) {
      auto frame = list();
      CHECK(frame);
      frame->record(receipt);
      CHECK(frame->install());
      upload(renderer);
      CHECK(frame->publishRecord() == source());
      base = script.inverted ? ~panel[0] : panel[0];
    } else {
      base = 40 + kind;
      memset(panel, script.inverted ? uint8_t(~base) : base, sizeof(panel));
      renderer.publishPresentation(source());
    }
    refreshes = 0;
  }
  const PresentationSource* source() const { return &receipt.source; }
  uint8_t picture() const {
    uint8_t value = base;
    for (const auto& popup : receipt.popups)
      if (popup.kind != ListBandPresentation::Popup::Kind::Empty)
        value =
            drawn([&](XpUiPlan* plan) { layer_draw(plan, uint8_t(popup.kind), popup.message, popup.value); }, value);
    for (const auto& label : labels) value = over(value, {label});
    if (choice >= 0) value = drawn([&](XpUiPlan* plan) { layer_draw(plan, 3, &widget, choice); }, value);
    return value;
  }

 private:
  static std::unique_ptr<ListBandPresentation> list() {
    static XpUiCommand commands[2];
    static XpUiScene scene;
    commands[0].kind = XP_UI_CLEAR;
    commands[1].kind = XP_UI_BITMAP;
    commands[1].resource = commands[1].generation = 1;
    scene.commands = commands;
    scene.command_count = 2;
    static const auto known = [](void*, uint32_t handle, uint32_t generation) -> uint8_t {
      return handle && generation;
    };
    static const auto ink = [](void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
      renderer.plan->draw('L', 3);
    };
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    const auto stamp = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
      return frame.stamp(ink, p, c, clip);
    };
    if (!frame || !frame->prepare({nullptr, nullptr, nullptr, known, ink}, stamp, true)) return nullptr;
    return frame;
  }
  struct Frozen {
    uint8_t value, strip[residentpanel::maxStride * residentpanel::bandRows];
  };
  static bool freeze(uint8_t value, DetachedRows& out) {
    auto rows = makeUniqueNoThrow<Frozen>();
    if (!rows) return false;
    rows->value = value;
    static constexpr DetachedRows::Operations operations{[](void* p, int, int count) -> const uint8_t* {
                                                           auto& rows = *static_cast<Frozen*>(p);
                                                           memset(rows.strip, rows.value,
                                                                  count * residentpanel::stride());
                                                           return rows.strip;
                                                         },
                                                         [](void* p) { delete static_cast<Frozen*>(p); }};
    out.adopt(rows.release(), operations);
    return true;
  }
  static bool replay(void* raw, PresentationSource::Use use, void* context, DetachedRows* out, bool) {
    auto& self = *static_cast<Screen*>(raw);
    struct Route {
      Route() { ++depth; }
      ~Route() { --depth; }
    } route;
    if (self.kind == NATIVE) {
      auto frame = list();
      if (!frame) return false;
      frame->replay(self.receipt);
      return frame->reproducesOriginal() && ListBandPresentation::deliver(std::move(frame), use, context, out);
    }
    if (out) return freeze(self.picture(), *out);
    uint8_t image[1]{self.base};
    if (self.kind == VIEWER) {
      auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
      // The image is on the stack of this route.
      const auto paint = [](void* image, const XpGlyphTarget& band) {
        CHECK(depth);
        memset(band.buffer, *static_cast<uint8_t*>(image), band.bufferLen);
        return true;
      };
      if (!frame || !frame->prepareRaster(paint, image, nullptr)) return false;
      frame->replay(self.receipt, false);
      return ListBandPresentation::deliver(std::move(frame), use, context, nullptr);
    }
    PresentationRows rows{&self, [](void* p, uint8_t* out, int, int count) {
                            CHECK(depth);
                            memset(out, static_cast<Screen*>(p)->picture(), count * residentpanel::stride());
                            return true;
                          }};
    if (self.supported)
      rows.popup = [](void* p, const PopupRequest& request) { return static_cast<Screen*>(p)->popup(request); };
    use(context, rows);
    return true;
  }
  bool popup(const PopupRequest& request) {
    CHECK(depth == 1 && sent);
    CHECK(request.message == sent->message && &request.bounds == &sent->bounds && request.progress == sent->progress);
    CHECK(request.refresh == sent->refresh && request.options == sent->options);
    ++requests;
    if (refuses) return false;
    // list/layered.rs reads the options first. render/actions.rs has labels only.
    if (request.options) {
      if (kind == PAGE) return false;
      CHECK(request.options->mark == OptionPopup::MARK);
      choice = request.progress;
    } else if (request.message) {
      if (labels.size() == 2) return false;
      labels.push_back({request.message, NO_BAR});
    } else {
      if (labels.empty() || request.progress < labels.back().second) return false;
      labels.back().second = request.progress;
    }
    drawDepth = depth;
    static uint8_t strip[residentpanel::maxStride * residentpanel::bandRows];
    XpDisplaySource bands{sizeof(XpDisplaySource),
                          this,
                          strip,
                          uint32_t(residentpanel::bandBytes()),
                          uint16_t(residentpanel::bandRows),
                          uint16_t(residentpanel::width()),
                          [](void* p, uint8_t* out, uint16_t, uint16_t rows) -> uint32_t {
                            const uint8_t value = static_cast<Screen*>(p)->picture();
                            memset(out, script.inverted ? ~value : value, rows * residentpanel::stride());
                            return XP_DISPLAY_OK;
                          }};
    CHECK(display.setResidentTextSource(&bands));
    request.refresh(renderer);
    display.setResidentTextSource(nullptr);
    renderer.publishPresentation(source());
    return true;
  }
};

static void shows(uint8_t picture) {
  const uint8_t wire = script.inverted ? ~picture : picture;
  const int bytes = residentpanel::height() * residentpanel::stride();
  CHECK(std::all_of(panel, panel + bytes, [&](uint8_t byte) { return byte == wire; }));
}
// The rows that a later screen reads from the shown source.
static void lends(uint8_t picture) {
  int value = -1;
  renderer.displayedSource()->withPresentationRows(
      [](void* out, PresentationRows& rows) {
        uint8_t strip[2 * residentpanel::maxStride];
        CHECK(rows.paintRows(strip, 11, 2));
        for (int i = 1; i < 2 * residentpanel::stride(); ++i) CHECK(strip[i] == strip[0]);
        *static_cast<int*>(out) = strip[0];
      },
      &value);
  CHECK(value == picture);
  DetachedRows frozen;
  CHECK(renderer.displayedSource()->captureDetachedRows(frozen, true) && frozen.prepare());
  CHECK(*frozen.band(0, 1) == picture);
  if (frozen.releasePixels()) CHECK(frozen.prepare() && *frozen.band(80, 80) == picture);
}
static const OwnedPresentation* layer() {
  const auto* shown = OwnedPresentation::from(renderer.displayedSource());
  return shown && shown->isOverlay() ? shown : nullptr;
}

enum Entry { SHOWN, PROVIDED, CANVAS };
static Rect box;
static bool submit(const char* message, int progress, const PresentationSource* provided = nullptr,
                   bool canvas = false) {
  if (message) box = BaseTheme::popupBounds(renderer, message);
  if (message && message != ram && !esp_ptr_in_drom(message)) {
    auto* free = std::find(std::begin(flash), std::end(flash), nullptr);
    CHECK(free != std::end(flash));
    *free = message;
  }
  const PopupRequest request{message, box, progress, upload};
  sent = &request;
  requests = 0;
  const bool ok = xp_popup_submit(&request, provided, canvas);
  sent = nullptr;
  CHECK(!depth && !display.source);
  return ok;
}
static uint8_t choose(const Screen& screen, const OptionPopup* options, int selection) {
  static const Rect none{};
  const PopupRequest request{nullptr, none, selection, upload, options};
  sent = &request;
  requests = 0;
  const uint8_t answer = layer_above(screen.source(), &request);
  sent = nullptr;
  CHECK(!depth && !display.source);
  return answer;
}
static void run(const std::function<void()>& test) {
  renderer.publishPresentation(nullptr);
  const int before = live;
  OptionPopup::geometries = refreshes = logs = 0;
  test();
  renderer.publishPresentation(nullptr);
  renderer.handoffPresentation(nullptr);
  lastLog = {};
  CHECK(live == before && !abandoned);
}
// A native list records after its route. The others draw while their rows are lent.
static void drewAt(Kind kind) { CHECK(drawDepth == (kind == NATIVE ? 0 : 1) && requests == (kind >= PAGE)); }

static void inPlace(Kind kind) {
  Screen screen(kind);
  const uint8_t base = screen.base;
  CHECK(submit("Loading", 0));
  drewAt(kind);
  CHECK(refreshes == 1 && !logs);
  shows(over(base, {{"Loading", NO_BAR}}));
  // The viewer keeps no popup: its next picture replaces them all.
  if (kind == VIEWER) {
    CHECK(!renderer.displayedSource());
    return;
  }
  CHECK(renderer.displayedSource() == screen.source());
  lends(over(base, {{"Loading", NO_BAR}}));
  CHECK(submit(nullptr, 30));
  drewAt(kind);
  shows(over(base, {{"Loading", 30}}));
  CHECK(submit("Indexing", 0) && submit(nullptr, 75));
  drewAt(kind);
  const uint8_t two = over(base, {{"Loading", 30}, {"Indexing", 75}});
  CHECK(two != base && two != over(base, {{"Loading", 30}}));  // A picture is one byte.
  shows(two);
  lends(two);
  CHECK(renderer.displayedSource() == screen.source() && refreshes == 4 && !logs);
  // A third label has no place there. The layer copies the rows with both labels.
  CHECK(submit("Third", 0) && layer() && layer()->root() == screen.source());
  shows(over(two, {{"Third", NO_BAR}}));
  lends(over(two, {{"Third", NO_BAR}}));
  CHECK(refreshes == 5 && !logs);
}

static void copied(Kind kind, bool canvas) {
  Screen screen(kind);
  strcpy(ram, "Built");
  const char* const text = canvas ? "Built" : ram;
  CHECK(submit(text, 0, nullptr, canvas) && layer() && layer()->root() == screen.source() && !requests);
  const uint8_t one = over(screen.base, {{"Built", NO_BAR}});
  memset(ram, '#', sizeof(ram) - 1);
  shows(one);
  lends(one);
  // A bar belongs to the label with the same box. Another box is a bar of its own.
  box = BaseTheme::popupBounds(renderer, "Built");
  CHECK(submit(nullptr, 25));
  shows(over(screen.base, {{"Built", 25}}));
  lends(over(screen.base, {{"Built", 25}}));
  box.width += 8;
  const Rect wide = box;
  CHECK(submit(nullptr, 50));
  // One plan has all labels of the layer.
  const uint8_t both = drawn(
      [&](XpUiPlan* plan) {
        layer_draw(plan, 1, "Built", 25);
        layer_draw(plan, 2, &wide, 50);
      },
      screen.base);
  shows(both);
  lends(both);
  CHECK(refreshes == 3 && !logs);
  // A label covers the labels of the same height that are not wider. A bar stays.
  CHECK(submit("Short", 0) && submit("Longer label", 0));
  shows(drawn(
      [&](XpUiPlan* plan) {
        layer_draw(plan, 1, "Built", 25);
        layer_draw(plan, 2, &wide, 50);
        layer_draw(plan, 1, "Longer label", NO_BAR);
      },
      screen.base));
  // After the index the next label starts on white, and the screen below stays the root.
  layer_clear();
  CHECK(submit("Loading", 0) && layer()->root() == screen.source());
  shows(over(0xff, {{"Loading", NO_BAR}}));
  lends(over(0xff, {{"Loading", NO_BAR}}));
  CHECK(!logs);
}

static void provided(Kind kind) {
  Screen screen(kind);
  CHECK(submit("Loading", 0, screen.source()) && !layer());
  drewAt(kind);
  shows(over(screen.base, {{"Loading", NO_BAR}}));
  if (kind == VIEWER) return;
  CHECK(submit("Second", 0, screen.source()) && !logs);
  // A provided source is the only place, so its refusal is the answer. The last picture stays.
  const uint8_t before = screen.picture();
  CHECK(!submit("Third", 0, screen.source()) && !layer());
  CHECK(logs == 1 && lastLog == "Popup refused by the screen below" && refreshes == 2);
  shows(before);
}

static void options(Kind kind) {
  Screen screen(kind);
  const int answer = choose(screen, &widget, 2);
  CHECK(answer == (kind == PAGE ? 2 : 0) && refreshes == (kind != PAGE));
  if (kind == PAGE) {
    CHECK(requests == 1);
    return;
  }
  drewAt(kind);
  const auto picture = [&](int selection) {
    return drawn([&](XpUiPlan* plan) { layer_draw(plan, 3, &widget, selection); }, screen.base);
  };
  shows(picture(2));
  CHECK(OptionPopup::geometries == (kind != LAYERED));
  if (kind == VIEWER) return;
  // A second paint of the same widget replaces the first.
  CHECK(!choose(screen, &widget, 1));
  shows(picture(1));
  lends(picture(1));
  // A message above the options.
  const uint8_t below = screen.picture();
  if (kind == NATIVE) {
    CHECK(submit("Loading", 0) && !layer());
    shows(over(below, {{"Loading", NO_BAR}}));
  }
}

static void unsupported(Kind kind) {
  Screen screen(kind);
  screen.supported = false;
  CHECK(choose(screen, &widget, 0) == 1 && !requests && !refreshes);
  CHECK(!submit("Loading", 0, screen.source()) && logs == 1 && !refreshes);
  CHECK(submit("Loading", 0) && layer() && !requests);
  shows(over(screen.base, {{"Loading", NO_BAR}}));
  screen.supported = true;
  renderer.publishPresentation(screen.source());
  screen.refuses = true;
  CHECK(submit("Loading", 0) && layer() && requests == 1 && logs == 1);
}

static void loan(Kind kind) {
  Screen screen(kind);
  if (kind != VIEWER) CHECK(submit("Loading", 0));
  struct Read {
    int visits = 0, at = -1, value = -1;
  } read;
  const auto visitor = [](void* raw, PresentationRows& rows) {
    auto& read = *static_cast<Read*>(raw);
    uint8_t line[residentpanel::maxStride];
    ++read.visits;
    read.at = depth;
    CHECK(rows.paintRows(line, 5, 1));
    read.value = line[0];
  };
  layer_visit(screen.source(), visitor, &read);
  CHECK(read.visits == 1 && read.at == (kind == NATIVE ? 0 : 1) && read.value == screen.picture());
}

// Refuse each block of a popup. It is on the panel, on the screen or on white, or the log tells why it is not.
static int refused(Kind kind, Entry entry, bool cover) {
  int refusals = 0;
  for (int index = 0;; ++index) {
    bool reached = false;
    run([&] {
      Screen screen(kind);
      if (cover) {
        strcpy(ram, "First");
        CHECK(submit(ram, 0) && layer());
      }
      const uint8_t below = cover ? over(screen.base, {{"First", NO_BAR}}) : screen.base;
      const auto* shown = renderer.displayedSource();
      const int count = refreshes, popups = int(screen.receipt.popups[0].kind);
      allocations = 0;
      refuseAt = index;
      const bool ok = submit("New", 0, entry == PROVIDED ? screen.source() : nullptr, entry == CANVAS);
      reached = allocations > index;
      refuseAt = -1;
      const auto label = [&](uint8_t base) {
        XpUiPlan plan;
        if (cover) layer_draw(&plan, 1, "First", NO_BAR);
        layer_draw(&plan, 1, "New", NO_BAR);
        return uint8_t(base * 31 + plan.drawn);
      };
      if (!ok) {
        ++refusals;
        CHECK(reached && refreshes == count && renderer.displayedSource() == shown && logs == 1);
        CHECK(int(screen.receipt.popups[0].kind) == popups);
        shows(below);
      } else {
        CHECK(refreshes == count + 1 && !logs);
        const uint8_t wire = script.inverted ? ~panel[0] : panel[0];
        const uint8_t full = cover ? label(screen.base) : over(screen.base, {{"New", NO_BAR}});
        CHECK(wire == full || (reached && wire == label(0xff)));
        shows(wire);
      }
    });
    if (!reached) return refusals;
  }
}

static void locked() {
  Screen screen(NATIVE);
  held = false;
  CHECK(submit("Loading", 0) && locks == 1 && unlocks == 1);
  CHECK(submit("Canvas", 0, nullptr, true) && locks == 1);  // Its caller has the lock.
  lockable = false;
  CHECK(!submit("Loading", 0) && locks == 1 && unlocks == 1 && refreshes == 2);
  lockable = held = true;
}
// A popup redraws the screen below in the orientation of that screen.
static void turned() {
  Screen screen(PAGE);
  script.orientation = 3;
  CHECK(submit("Canvas", 0, nullptr, true));
  const uint8_t picture = over(screen.base, {{"Canvas", NO_BAR}});
  shows(picture);
  script.orientation = 0;
  CHECK(over(screen.base, {{"Canvas", NO_BAR}}) != picture);
  lends(picture);
  CHECK(script.orientation == 0);
}

int main() {
  trace.setstate(std::ios::badbit);  // World.h traces the calls of the viewer. This test looks at results.
  lastLog.reserve(100);
  for (bool inverted : {false, true}) {
    script.inverted = inverted;
    for (Kind kind : {NATIVE, VIEWER, PAGE, LAYERED}) {
      run([&] { inPlace(kind); });
      for (bool canvas : {false, true}) run([&] { copied(kind, canvas); });
      run([&] { provided(kind); });
      run([&] { options(kind); });
      if (kind >= PAGE) run([&] { unsupported(kind); });
      run([&] { loan(kind); });
      const int direct = refused(kind, SHOWN, false), alone = refused(kind, PROVIDED, false),
                canvas = refused(kind, CANVAS, false), above = refused(kind, SHOWN, true);
      if (!inverted)
        printf("%s: a popup in place, copied, lent and refused %d, %d, %d and %d times\n", names[kind], direct, alone,
               canvas, above);
    }
    run(locked);
    run(turned);
    locks = unlocks = 0;
  }
}
