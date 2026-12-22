#include <Memory.h>
#include <xp_ui_boot.h>
#include <xp_ui_network.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <string>

#include "../h4/Layout.h"

using Source = PresentationSource;
using XpSplashReplay = Source::Replay;
using Ops = DetachedRows::Operations;
using Strip = std::array<uint8_t, residentpanel::bandRows * residentpanel::maxStride>;
extern "C" {
void start(GfxRenderer*);
void publish(GfxRenderer*, const Source*);
bool matches(GfxRenderer*, const Source*, void*, Source::Replay);
bool recover();
bool overlay(const Source*, DetachedRows*, bool);
void h4_take(DetachedRows* rows, void** owner, const Ops** ops) { rows->take(*owner, *ops); }
void adopt(DetachedRows* rows, void* owner, const Ops* ops) {
  assert(!*rows);
  rows->adopt(owner, *ops);
}
}

static std::string events;
static bool held, denied, refused, noFrame;
static const Source* beforeRefresh;
static int drops, expectedAngle;
struct RenderLock {
  RenderLock() {
    assert(!held);
    held = true;
    events += "lock ";
  }
  ~RenderLock() {
    held = false;
    events += "unlock ";
  }
  static bool heldByCaller() { return held; }
};
struct Display {
  bool bands = true;
  bool usesBandPath() const { return bands; }
  bool isInverted() const { return false; }
} display;

class GfxRenderer {
 public:
  mutable const Source* lastSource = nullptr;
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable Source directSource{};
#include "renderer.inc"
  enum Orientation { Portrait, Landscape, Inverted, Clockwise };
  int angle = Portrait;
  int getOrientation() const { return angle; }
  void setOrientation(int value) { angle = value; }
  void displayBuffer() const {
    assert(held && displayedSource() == beforeRefresh);
    events += "refresh ";
  }
} renderer;

extern "C" {

void publish_receipt(GfxRenderer* gfx, const Source* receipt) { gfx->publishPresentation(receipt); }
const Source* borrow_root(GfxRenderer* gfx) { return gfx->presentationSource(); }
bool allow_frame() { return !noFrame; }
int portrait(GfxRenderer* gfx) {
  assert(gfx == &renderer);
  return std::exchange(gfx->angle, GfxRenderer::Portrait);
}
void restore_angle(GfxRenderer* gfx, int angle) { gfx->setOrientation(angle); }
bool admit(GfxRenderer* gfx) {
  assert(gfx == &renderer && gfx->angle == GfxRenderer::Portrait);
  events += "logo ";
  return !denied;
}
void dropped() { ++drops; }
}

struct BootSplashPresentation {
  static bool replay(void*, Source::Use, void*, DetachedRows*, bool);
  static bool prepareRows(GfxRenderer& gfx, DetachedRows& rows) {
    if (!admit(&gfx) || !allow_frame()) return false;
    static constexpr Ops OPS{[](void* raw, int first, int count) -> const uint8_t* {
                               auto* pixels = static_cast<Strip*>(raw)->data();
                               for (int i = 0; i < count; ++i) memset(pixels + i * 99, first + i, 99);
                               return pixels;
                             },
                             [](void* raw) {
                               delete static_cast<Strip*>(raw);
                               dropped();
                             },
                             nullptr,
                             nullptr,
                             [](void* raw) { return static_cast<Strip*>(raw)->data(); },
                             [](void*) -> size_t { return 64; },
                             true};
    auto strip = makeUniqueNoThrow<Strip>();
    assert(strip);
    rows.adopt(strip.release(), OPS);
    return true;
  }
};

struct ResidentImageFrame {
  GfxRenderer& gfx;
  bool (*paint)(void*, const XpGlyphTarget&, uint8_t);
  void* context;
  bool install(bool) {
    assert(held && gfx.angle == expectedAngle);
    beforeRefresh = gfx.displayedSource();
    auto& rows = *static_cast<PresentationRows*>(context);
    assert(!rows.popup && rows.redrawScratch);
    Strip dst{};
    XpGlyphTarget target{};
    target.originY = 480;
    target.rows = 48;
    target.buffer = dst.data();
    assert(paint(context, target, 0));
    assert(dst.front() == uint8_t(480) && dst[48 * 99 - 1] == uint8_t(527));
    events += "install ";
    return !refused;
  }
};

struct Record {
  struct {
    Source source;
    uint16_t commands = 0;
  } receipt;
  uint32_t label = 0;
};
using CrashRecord = Record;
using WifiPresentation = Record;
struct SimpleBands {
  uint32_t headerId;
  struct {
    void publishRecord() {}
  } frame;
};
static bool startupGone;
struct StartupBands : SimpleBands {
  Record next;
  Record* slot = nullptr;
  ~StartupBands() {
    assert(!renderer.displayedSource());
    startupGone = true;
  }
};
struct WifiBands : SimpleBands {
  Record next;
  Record* slot;
};
#define LOG_INF(...) ((void)0)

struct ToolbarUpdate {
  const Source* presentation;
  unsigned references = 1;
  static ToolbarUpdate* pending();
  void drop() {
    assert(references);
    --references;
  }
  bool paintRows(uint8_t*, int, int) { return references != 0; }
};
static ToolbarUpdate* pendingPage;
ToolbarUpdate* ToolbarUpdate::pending() { return pendingPage; }
struct ListBandPresentation {
  struct Receipt {
    Source source;
  };
};
struct NavigationList {
  static void handoff(GfxRenderer& gfx, OwnedPresentation* next) { gfx.handoffPresentation(next); }
};
struct EndOfBookOptions {
  ListBandPresentation::Receipt theme;
  bool& attempted;
  OwnedPresentation* next() {
    attempted = true;
    return nullptr;
  }
  ~EndOfBookOptions();
};
#include "native.inc"
#include "parent.inc"

extern "C" void publish_direct(GfxRenderer* gfx, void* owner, Source::Replay replay) {
  assert(gfx == &renderer && owner == gfx && startupGone);
  xp_native_splash_publish(replay);
}

// Q3's guard runs separately in viewer_popup.py. Exercise the real direct
// slot check for both the frozen parent and the new replay identity.
extern "C" bool restoreMixed(Source::Replay splash) {
  if (!display.usesBandPath()) return false;
  auto expected =
      renderer.directSource.replay == BootSplashPresentation::replay ? BootSplashPresentation::replay : splash;
  if (RenderLock::heldByCaller()) return xp_native_restore_navigation(expected);
  RenderLock lock;
  return xp_native_restore_navigation(expected);
}

static void boot(bool rust) {
  publish(&renderer, nullptr);
  auto startup = makeUniqueNoThrow<StartupBands>();
  assert(startup);
  startupGone = false;
  startup->headerId = XP_UI_BOOT_HEADER;
  startup->next.receipt.source = {&renderer, BootSplashPresentation::replay};
  if (rust) {
    startup.reset();
    start(&renderer);
  } else {
    finishBoot(startup.release());
  }
  assert(startupGone && renderer.displayedSource() == &renderer.directSource);
  assert(renderer.directSource.owner == &renderer);
  assert((renderer.directSource.replay == BootSplashPresentation::replay) == !rust);
}

static void checkRows(PresentationRows& rows) {
  assert(rows.redrawScratch && !rows.popup && renderer.angle == expectedAngle);
  Strip dst{};
  for (auto* pixels : {dst.data(), rows.redrawScratch}) {
    for (int first : {480, 400, 480, 0}) {
      const int n = std::min(80, 528 - first);
      memset(pixels, 0xcd, 99 * n);
      assert(rows.paintRows(pixels, first, n));
      for (int i = 0; i < n * 99; ++i) assert(pixels[i] == uint8_t(first + i / 99));
    }
  }
}

struct Origin final : OwnedPresentation {
  bool& gone;
  explicit Origin(bool& gone) : gone(gone) {}
  ~Origin() override { gone = true; }
  bool rows(Use use, void* context, DetachedRows* out, bool repeat) override {
    events += "origin ";
    return BootSplashPresentation::replay(&renderer, use, context, out, repeat);
  }
};

static void splashCases(bool rust, int angle) {
  boot(rust);
  renderer.angle = expectedAngle = angle;
  const auto* source = renderer.presentationSource();
  drops = 0;
  assert(source->withPresentationRows([](void*, PresentationRows& rows) { checkRows(rows); }, nullptr));
  assert(drops == 1);
  DetachedRows frozen;
  assert(source->captureDetachedRows(frozen, true));
  assert(frozen.prepare() && frozen.allBandsPrepared() && !frozen.releasePixels() && frozen.planBytes() == 64);
  assert(frozen.redrawScratch() && frozen.band(47, 1)[98] == 47);
  frozen.reset();
  assert(drops == 2);
  noFrame = true;
  assert(!source->captureDetachedRows(frozen) && !frozen && renderer.angle == angle);
  noFrame = false;
  if (rust) {
    assert(!source->replay(&renderer, nullptr, nullptr, nullptr, false));
    assert(!source->replay(&renderer, [](void*, PresentationRows&) { assert(false); }, nullptr, &frozen, false));
  }
  // Both identities must restore the root under an old overlay after failed open.
  bool gone = false;
  auto popup = makeUniqueNoThrow<Origin>(gone);
  assert(popup);
  popup->replaceUnderlay(source);
  publish(&renderer, popup.get());
  popup.release()->release();
  const auto* displayed = renderer.displayedSource();
  assert(displayed != source && matches(&renderer, source, &renderer, source->replay));
  events.clear();
  denied = true;
  assert(!recover() && renderer.angle == angle && events == "lock logo unlock ");
  denied = false;
  refused = true;
  events.clear();
  assert(!recover() && events == "lock logo install unlock ");
  assert(!gone && renderer.displayedSource() == displayed && drops == 3);
  refused = false;
  events.clear();
  assert(recover() && events == "lock logo install refresh unlock ");
  assert(gone && renderer.displayedSource() == source && drops == 4);
  events.clear();
  held = true;
  assert(!xp_native_restore_navigation(nullptr));
  assert(recover() && events == "logo install refresh ");
  held = false;
  display.bands = false;
  events.clear();
  assert(!recover() && events.empty());
  display.bands = true;
  assert(source->withPresentationRows(
      [](void*, PresentationRows& rows) {
        publish(&renderer, nullptr);
        checkRows(rows);
      },
      nullptr));
  assert(!renderer.displayedSource() && !recover() && drops == 6);
}

static bool other(void*, Source::Use, void*, DetachedRows* out, bool) {
  assert(out);  // Only the refused detached capture may invoke this owner.
  return false;
}

static void handoffs() {
  Source home{&renderer, replayHome};
  publish(&renderer, &home);
  assert(replayHome(&renderer, nullptr, nullptr, nullptr, false));
  assert(!replayHome(&home, nullptr, nullptr, nullptr, false));
  home.replay = other;
  assert(!replayHome(&renderer, nullptr, nullptr, nullptr, false));
  for (bool current : {false, true}) {
    bool attempted = false;
    {
      EndOfBookOptions end{{home}, attempted};
      publish(&renderer, current ? &end.theme.source : &home);
    }
    assert(attempted == current);
    assert(renderer.displayedSource() == (current ? nullptr : &home));
  }
  publish(&renderer, nullptr);
}

struct Wifi {
  Record* slot;
  const XpUiCommand* commands;
  size_t capacity;
  uint32_t label;
};
extern "C" void finish(WifiBands*);
extern "C" void* xp_wifi_capture_text(Wifi*, uint32_t*, Source::Replay*);
static int deliveries;
static bool denyCopy;
extern "C" void* xp_native_simple_band_prepare(uint8_t screen, const void*, size_t, const XpUiScene* view, const void*,
                                               void* operands) {
  struct Delivery {
    Source::Use visit;
    void* context;
    DetachedRows* out;
    bool repeat;
    bool delivered;
  };
  struct Binding {
    Record* slot;
    Source::Replay replay;
    Delivery* delivery;
  };
  const auto& b = *static_cast<Binding*>(operands);
  auto& rows = *b.delivery;
  const auto& receipt = b.slot->receipt;
  assert(screen == 4 && receipt.source.replay == b.replay && b.slot->label == 17);
  assert(view->commands == static_cast<Wifi*>(receipt.source.owner)->commands);
  assert(view->command_count == receipt.commands && view->generation == 1 && !view->text && !view->interactions);
  assert(rows.out && rows.repeat && !rows.visit);
  ++deliveries;
  rows.delivered = !denyCopy;
  return nullptr;
}

static void wifiReplay() {
  XpUiCommand commands[3]{};
  Record slot{};
  Wifi owner{&slot, commands, 3, 0};
  for (bool labels : {false, true}) {
    auto frame = makeUniqueNoThrow<WifiBands>();
    frame->headerId = XP_UI_WIFI_HEADER;
    auto& next = frame->next;
    owner.label = labels ? 17 : 0;
    next.receipt.source.owner = &owner;
    next.receipt.commands = 2;
    frame->slot = static_cast<Record*>(xp_wifi_capture_text(&owner, &next.label, &next.receipt.source.replay));
    assert(frame->slot == (labels ? &slot : nullptr));
    if (frame->slot) publish(&renderer, &next.receipt.source);
    finish(frame.release());
    assert(renderer.presentationSource() == (labels ? &slot.receipt.source : nullptr));
  }
  owner.label = 23;
  auto& source = slot.receipt.source;
  const auto replay = source.replay;
  DetachedRows out;
  deliveries = 0;
  assert(!replay(nullptr, nullptr, nullptr, &out, true));
  assert(!replay(&owner, nullptr, nullptr, nullptr, false));
  assert(!replay(&slot, nullptr, nullptr, &out, true));
  source.replay = other;
  assert(!replay(&owner, nullptr, nullptr, &out, true));
  source.replay = replay;
  Record wrong = slot;
  publish(&renderer, &wrong.receipt.source);
  assert(!replay(&owner, nullptr, nullptr, &out, true));
  publish(&renderer, &source);
  for (unsigned count : {0, 4, 65535}) {
    slot.receipt.commands = count;
    assert(!replay(&owner, nullptr, nullptr, &out, true));
  }
  assert(!deliveries);
  for (unsigned count : {1, 2, 3}) {
    slot.receipt.commands = count;
    denyCopy = false;
    assert(replay(&owner, nullptr, nullptr, &out, true));
    denyCopy = true;
    assert(!replay(&owner, nullptr, nullptr, &out, true));
  }
  assert(deliveries == 6);
  publish(&renderer, nullptr);
  assert(!replay(&owner, nullptr, nullptr, &out, true));
}

static void identity(bool rust) {
  boot(rust);
  const auto pair = renderer.directSource;
  Source first = pair, second = pair;
  assert(!matches(&renderer, &first, pair.owner, pair.replay));
  publish(&renderer, &first);
  assert(matches(&renderer, &first, pair.owner, pair.replay) && !recover());
  assert(!matches(&renderer, &second, pair.owner, pair.replay));
  assert(!matches(&renderer, &first, &second, pair.replay));
  assert(!matches(&renderer, &first, pair.owner, other));
  renderer.forgetDirectPresentation(pair.owner);
  assert(renderer.displayedSource() == &first);
  renderer.publishPresentation(&first, pair.replay);
  assert(!recover());
  renderer.publishPresentation(pair.owner, other);
  assert(!recover() && !matches(&renderer, &renderer.directSource, pair.owner, pair.replay));
  renderer.forgetDirectPresentation(pair.owner);
  assert(!renderer.displayedSource());

  // Menu forget tests the original command range, including its open end.
  alignas(Source) XpUiCommand spare[3]{};
  static_assert(sizeof(Source) <= sizeof(spare[1]) && sizeof(spare[1]) % alignof(Source) == 0);
  auto* tail = new (&spare[1]) Source(pair);
  publish(&renderer, tail);
  xp_native_menu_forget(spare, 1);
  assert(renderer.presentationSource() == tail);
  xp_native_menu_forget(spare, 2);
  assert(!renderer.presentationSource());

  // A successful Wi-Fi receipt moves to its stable slot only on exact identity.
  for (bool committed : {false, true}) {
    Record slot{{{&slot, other}}};
    auto wifi = makeUniqueNoThrow<WifiBands>();
    assert(wifi);
    wifi->headerId = XP_UI_WIFI_HEADER;
    wifi->next.receipt.source = pair;
    wifi->slot = &slot;
    publish(&renderer, committed ? &wifi->next.receipt.source : &first);
    finish(wifi.release());
    assert(slot.receipt.source.owner == (committed ? pair.owner : &slot));
    assert(renderer.presentationSource() == (committed ? &slot.receipt.source : &first));
    publish(&renderer, nullptr);
  }
  wifiReplay();
  ToolbarUpdate page{&first};
  pendingPage = &page;
  auto settle = [](void* raw, PresentationRows& rows) {
    auto* page = static_cast<ToolbarUpdate*>(raw);
    assert(page->references == 2);
    page->drop();
    pendingPage = nullptr;
    uint8_t dst[99]{};
    assert(rows.paintRows(dst, 0, 1));
  };
  assert(!borrowPendingToolbar(second, settle, &page));
  assert(borrowPendingToolbar(first, settle, &page) && !page.references);
}

static void navigation(bool rust) {
  boot(rust);
  renderer.angle = expectedAngle = GfxRenderer::Clockwise;
  bool gone = false, popupGone = false;
  auto origin = makeUniqueNoThrow<Origin>(gone);
  auto popup = makeUniqueNoThrow<Origin>(popupGone);
  assert(popup && origin);
  auto* saved = origin.get();
  popup->replaceUnderlay(renderer.presentationSource());
  publish(&renderer, popup.get());
  popup.release()->release();
  renderer.handoffPresentation(origin.release());
  assert(renderer.presentationSource() == saved && renderer.navigationOrigin() == saved);
  events.clear();
  refused = true;
  assert(!recover() && events == "lock origin logo install unlock ");
  assert(!popupGone && !gone && renderer.navigationOrigin() == saved && renderer.angle == expectedAngle);
  refused = false;
  events.clear();
  assert(recover() && popupGone && !gone && events == "lock origin logo install refresh unlock ");
  publish(&renderer, nullptr);
  assert(renderer.navigationOrigin() == saved && !gone);
  assert(recover() && renderer.displayedSource() == saved);
  assert(saved->withPresentationRows(
      [](void* raw, PresentationRows& rows) {
        start(&renderer);
        assert(!*static_cast<bool*>(raw) && !renderer.navigationOrigin());
        checkRows(rows);
      },
      &gone));
  assert(gone);
}

struct Parent {
  bool ready, guaranteed;
  int prepares = 0, releases = 0;
  Strip pixels{};
  static bool capture(void* raw, Source::Use use, void*, DetachedRows* out, bool repeat) {
    assert(!use && out && repeat == out->forSleep && out->allowChangedSource != repeat);
    static constexpr Ops BASIC{[](void* raw, int first, int n) -> const uint8_t* {
                                 auto& parent = *static_cast<Parent*>(raw);
                                 assert(!parent.releases && parent.prepares == 1);
                                 if (first == 4 && !parent.guaranteed) return nullptr;
                                 memset(parent.pixels.data(), first, 99 * n);
                                 return parent.pixels.data();
                               },
                               [](void* raw) { ++static_cast<Parent*>(raw)->releases; },
                               [](void* raw) {
                                 auto& parent = *static_cast<Parent*>(raw);
                                 ++parent.prepares;
                                 return parent.ready;
                               },
                               nullptr,
                               nullptr,
                               [](void*) -> size_t { return 128; }};
    static constexpr auto ALL = [] {
      auto ops = BASIC;
      ops.allBandsPrepared = true;
      return ops;
    }();
    out->adopt(raw, static_cast<Parent*>(raw)->guaranteed ? ALL : BASIC);
    return true;
  }
};

static void nativeUnderlay(bool guaranteed) {
  DetachedRows out;
  out.forSleep = guaranteed;
  out.allowChangedSource = !guaranteed;
  Parent parent{false, guaranteed};
  Source receipt{&parent, other};
  assert(!overlay(&receipt, &out, guaranteed) && !out);
  receipt.replay = Parent::capture;
  assert(!overlay(&receipt, &out, guaranteed) && !out && parent.releases == 1);
  parent = {true, guaranteed};
  noFrame = true;
  assert(!overlay(&receipt, &out, guaranteed) && !out && parent.prepares == 1 && parent.releases == 1);
  noFrame = false;
  parent = {true, guaranteed};
  publish(&renderer, &receipt);
  assert(overlay(renderer.presentationSource(), &out, guaranteed));
  publish(&renderer, nullptr);
  receipt = {};
  assert(!parent.releases && out.allBandsPrepared() == guaranteed && out.planBytes() == 192);
  assert(out.prepare() && !out.releasePixels() && parent.prepares == 1);
  auto* strip = out.redrawScratch();
  assert(strip && strip != parent.pixels.data());
  for (int y : {3, 4, 3}) {
    memset(strip, 0, 198);
    const auto* data = out.band(y, 2);
    if (!guaranteed && y == 4) {
      assert(!data);
      continue;
    }
    assert(data == strip);
    for (int i = 0; i < 198; ++i) assert(data[i] == (i % 99 ? y : 255 - y));
  }
  out.reset();
  assert(parent.releases == 1 && !out);
}

int main() {
  for (bool rust : {false, true}) {
    identity(rust);
    splashCases(rust, GfxRenderer::Portrait);
    splashCases(rust, GfxRenderer::Landscape);
    splashCases(rust, GfxRenderer::Inverted);
    splashCases(rust, GfxRenderer::Clockwise);
    navigation(rust);
  }
  handoffs();
  nativeUnderlay(false);
  nativeUnderlay(true);
}
