#pragma once

// The renderer observes the same recording calls as the geometry comparison.
static GfxRenderer renderer;
bool xp_font_screen_page_pixels(const XpLoadedFonts*, int32_t, const char*, uint8_t) { return true; }
void xp_ui_plan_drop(XpUiPlan* plan) { delete plan; }
static const char FIRST[] = "first";
static const char SECOND[] = "second";
static bool esp_ptr_in_drom(const void* p) { return p == FIRST || p == SECOND; }
struct Display {
  Frame::Source* active = nullptr;
  bool window = false;
  bool supportsProgressWindow() const { return window; }
  void abandonResidentText() { events += 'X'; }

  bool setResidentTextSource(Frame::Source* source, bool = false) {
    events += source ? 'I' : 'D';
    active = installOk ? source : nullptr;
    if (!source) return true;
    if (whiteFault == WhiteFault::Generation) ++fontTableGeneration;
    assert(source->scratch && source->bytes == residentpanel::bandBytes());
    static_cast<Frame*>(source->owner)->completedRows = transferredRows;
    return installOk;
  }
  bool usesBandPath() const { return true; }
  bool isInverted() const { return whiteFault == WhiteFault::Inversion; }
} display;
struct ResidentImageFrame {
  GfxRenderer& target;
  bool (*paint)(void*, const XpGlyphTarget&, uint8_t);
  void* context;
  bool install(bool) {
    if (!installOk) return false;
    uint8_t strip[residentpanel::maxStride]{};
    XpGlyphTarget band{};
    band.buffer = strip;
    band.rows = 1;
    return paint(context, band, 0);
  }
};

#define XP_HOME_BAND_TEST
#include "white.inc"
#undef XP_HOME_BAND_TEST
#include "replay.inc"
static uint32_t digest(uint32_t value, uint8_t*, size_t) { return value; }
#define FREEINK_BAND_ONLY 1
#include "feed.inc"
#undef FREEINK_BAND_ONLY

static void refresh(const GfxRenderer&) {
  events += 'F';
  ++refreshes;
}

static std::string recorded(const char* text, int width, int16_t value) {
  Frame frame;
  frame.renderer.measured = width;
  assert(frame.capturePopup(message(text, value), 0));
  return frame.popupPlans[0]->calls.str();
}

static void toolbarRetry() {
  const ReaderActionLabels labels{{FIRST, SECOND}, {70, 40}};
  OptionPopup dialog;
  ToolbarPlan toolbar;
  const auto expected = [](int width) {
    return recorded(FIRST, width, 70) + recorded(SECOND, width, 40) + " toolbar dialog 3";
  };
  const auto before = expected(113);
  const auto after = expected(177);
  assert(before != after);
  renderer.measured = 113;
  widthOnReload = &renderer.measured;
  admission = XP_FONT_SCREEN_RELOADED;
  scans = pins = loads = ends = 0;
  assert(toolbar.record({}, {}, &labels, &dialog, 3, 24576));
  assert(scans == 1 && pins == 1 && loads == 1 && ends == 1);
  assert(firstPass == before && toolbar.plan->calls.str() == after);
  allocations = 0;
  denied = 2;
  assert(!toolbar.record({}, {}, &labels, &dialog, 3, 24576));
  assert(!toolbar.plan && allocations == 2 && loads == 2 && pins == 1);
  denied = 0;
  widthOnReload = nullptr;
  admission = XP_FONT_SCREEN_BOUND;
}

struct ReaderPage {
  ReaderActionLabels labels{{FIRST, SECOND}, {70, 40}};
  unsigned saves = 0;
  static bool remember(void* p, const ReaderActionLabels& next) {
    auto& page = *static_cast<ReaderPage*>(p);
    events += 'S';
    ++page.saves;
    page.labels = next;
    return true;
  }
  static bool replay(void*, PresentationSource::Use use, void* context, DetachedRows* out, bool) {
    if (out) {
      static constexpr DetachedRows::Operations ops{nullptr, [](void*) {}, [](void*) { return true; }, [](void*) {}};
      out->adopt(nullptr, ops);
    } else {
      PresentationRows rows{};
      use(context, rows);
    }
    return true;
  }
  bool submit(const PopupRequest& request) {
    struct Update {
      const PopupRequest& request;
      bool result = false;
    } update{request};
    assert(ReaderActionPresentation::replay(
        renderer, {this, replay}, replay, labels, remember,
        [](void* p, PresentationRows& rows) {
          auto& update = *static_cast<Update*>(p);
          update.result = rows.popup(rows.owner, update.request);
        },
        &update, nullptr, false));
    return update.result;
  }
};

static void actionReplay() {
  ReaderPage page;
  renderer.measured = 113;
  const auto box = BaseTheme::popupBounds(renderer, SECOND);
  refreshes = publications = 0;
  ReaderPage pending;
  pending.labels = {{FIRST}, {70, ReaderActionLabels::noProgress}};
  transferredRows = residentpanel::height() - 1;
  events.clear();
  assert(pending.submit({SECOND, box, 0, refresh}));
  assert(events.ends_with(transferredRows == residentpanel::height() ? "BIFSUD" : "BIFD"));
  assert(!pending.labels.messages[1] && !pending.saves && !publications && refreshes == 1);
  transferredRows = residentpanel::height();
  events.clear();
  assert(pending.submit({SECOND, box, 0, refresh}));
  assert(events.ends_with(transferredRows == residentpanel::height() ? "BIFSUD" : "BIFD"));
  assert(pending.labels.messages[1] == SECOND && pending.labels.progress[1] == ReaderActionLabels::noProgress);
  assert(pending.saves == 1 && publications == 1 && refreshes == 2);

  refreshes = publications = 0;
  assert(!page.submit({nullptr, box, 39, refresh}));
  assert(!page.submit({nullptr, box, 101, refresh}));
  assert(!page.submit({"third", box, 0, refresh}));
  for (auto field : {&Rect::x, &Rect::y, &Rect::width, &Rect::height}) {
    auto shifted = box;
    ++(shifted.*field);
    assert(!page.submit({nullptr, shifted, 41, refresh}));
  }
  installOk = false;
  assert(!page.submit({nullptr, box, 41, refresh}));
  installOk = true;
  assert(!refreshes && !publications && !page.saves);
  transferredRows = residentpanel::height() - 1;
  assert(page.submit({nullptr, box, 41, refresh}));
  assert(refreshes == 1 && !publications && !page.saves && page.labels.progress[1] == 40);
  transferredRows = residentpanel::height();
  assert(page.submit({nullptr, box, 40, refresh}));
  assert(page.submit({nullptr, box, 41, refresh}));
  assert(refreshes == 3 && publications == 2 && page.saves == 2);
  assert(page.labels.messages[0] == FIRST && page.labels.progress[0] == 70);
  assert(page.labels.messages[1] == SECOND && page.labels.progress[1] == 41);

  const auto layers = [](int width) { return recorded(FIRST, width, 70) + recorded(SECOND, width, 41); };
  assert(painted == layers(113));
  DetachedRows rows;
  assert(ReaderActionPresentation::replay(renderer, {&page, ReaderPage::replay}, ReaderPage::replay, page.labels,
                                          ReaderPage::remember, nullptr, nullptr, &rows, true));
  painted.clear();
  assert(rows.band(0, 1) && painted == layers(113));
  assert(rows.releasePixels() && rows.planBytes() == 0);
  renderer.measured = 177;
  assert(rows.prepare() && rows.band(0, 1) && painted == layers(177));
  assert(rows.releasePixels() && rows.planBytes() == 0);
  reject = true;
  assert(!rows.prepare() && !rows);
  reject = false;
}

static void transientReplay() {
  GfxRenderer target;
  const auto wide = BaseTheme::popupBounds(target, FIRST);
  const auto narrow = BaseTheme::popupBounds(target, SECOND);
  PopupPresentation first(target, nullptr), second(target, nullptr), updated(target, nullptr), moved(target, nullptr);
  char copy[] = "first";
  assert(first.setMessages(nullptr, {copy, wide, 0, refresh}));
  copy[0] = 'X';
  assert(second.setMessages(&first, {SECOND, narrow, 0, refresh}));
  assert(second.count == 2 && !strcmp(second.messages[0].message, FIRST) && second.messages[1].message == SECOND);
  assert(updated.setMessages(&second, {nullptr, narrow, 75, refresh}));
  assert(updated.count == 2 && updated.messages[1].value == 75);
  assert(moved.setMessages(&updated, {nullptr, wide, 15, refresh}));
  assert(moved.count == 3 && moved.messages[1].value == 75 && moved.messages[2].kind == Popup::Kind::Progress);
  assert(moved.messages[2].progressBounds == moved.progressBoxes.get() &&
         moved.messages[2].progressBounds->width == wide.width);
  PopupPresentation reduced(target, nullptr);
  assert(reduced.setMessages(&updated, {nullptr, narrow, 15, refresh}));
  assert(reduced.count == 2 && reduced.messages[1].value == 15);
  PopupPresentation replaced(target, nullptr);
  assert(replaced.setMessages(&updated, {FIRST, wide, 0, refresh}) && replaced.count == 1);

  target.setOrientation(GfxRenderer::Orientation::Landscape);
  PopupPresentation::Snapshot snapshot(updated, false);
  reject = true;
  assert(!PopupPresentation::Snapshot::prepare(&snapshot) && !snapshot.frame);
  assert(target.getOrientation() == GfxRenderer::Orientation::Landscape);
  reject = false;
  for (int width : {113, 177}) {
    target.measured = width;
    assert(PopupPresentation::Snapshot::prepare(&snapshot));
    assert(snapshot.frame->popupPlans[0]->calls.str() ==
           recorded(FIRST, width, INT16_MIN) + recorded(SECOND, width, 75));
    assert(target.getOrientation() == GfxRenderer::Orientation::Landscape);
    snapshot.frame.reset();
  }
  refreshes = publications = 0;
  installOk = false;
  assert(!restorePopupUnderlay(target, &updated));
  assert(!refreshes && !publications);
  installOk = true;
  painted.clear();
  assert(restorePopupUnderlay(target, &updated));
  assert(painted == recorded(FIRST, 177, INT16_MIN) + recorded(SECOND, 177, 75));
  assert(refreshes == 1 && publications == 1 && target.displayedSource() == &updated);

  // Index completion affects the next message, leaving the saved layers intact until then.
  updated.clearWorkingCanvas();
  assert(updated.count == 2 && refreshes == 1 && publications == 1);
  PopupPresentation next(target, nullptr);
  assert(next.show({SECOND, narrow, 0, refresh}));
  assert(next.whiteUnderlay && next.count == 1 && next.messages[0].message == SECOND);
  assert(target.displayedSource() == &next && refreshes == 2 && publications == 2);
}

struct RenderLock {
  static inline bool held;
  static bool heldByCaller() {
    events += 'L';
    renderer.measured = 177;
    renderer.line = 31;
    return held;
  }
};
static void refreshPopup(const GfxRenderer& r) {
  refresh(r);
  auto* source = display.active;
  assert(source && source->width == residentpanel::width() && source->rows == 80);
  if (whiteFault == WhiteFault::Transfer) {
    display.window = true;
    for (auto [first, rows] : {std::pair{0, 0}, {480, 49}, {320, 81}, {400, 80}}) {
      assert(source->read(source->owner, source->scratch, first, rows) == XP_DISPLAY_INVALID);
    }
    display.window = false;
    assert(source->read(source->owner, nullptr, 480, 48) == XP_DISPLAY_INVALID);
    return;
  }
  assert(source->read(source->owner, source->scratch, 480, 48) == 0);
}
static bool drawSourcePopup(const GfxRenderer&, const PopupRequest&, const PresentationSource* = nullptr) {
  assert(false);
}
static bool presentTransientPopup(GfxRenderer&, const PopupRequest&) { assert(false); }
#include "entry.inc"

static void whiteChecks() {
  const auto owner = "O" + std::to_string(sizeof(Frame));
  const auto strip = "A" + std::to_string(residentpanel::bandBytes());
  const auto slot = "A" + std::to_string(sizeof(Frame::OwnedPlan));
  const auto plan = "P" + std::to_string(24576 - planArrayOverhead - sizeof(Frame::OwnedPlan));
  const auto prefix = "W113HL" + owner + strip + slot + plan;
  for (int fail = 0; fail <= 6; ++fail) {
    events.clear();
    allocations = refreshes = publications = 0;
    denied = fail <= 4 ? fail : 0;
    installOk = fail != 5;
    renderer.measured = 113;
    renderer.line = 23;
    RenderLock::held = fail != 6;
    XpUiRect box{};
    assert(xp_native_popup_band(reinterpret_cast<const uint8_t*>(FIRST), &box, 0, true, nullptr));
    assert(box.w == 113 + 2 * GUI.metrics.popupMarginX && box.h == 23 + 2 * GUI.metrics.popupMarginY);
    assert(!publications && refreshes == (fail == 0));
    const std::string expected[] = {
        prefix + "W177HBIFD", "W113HL" + owner, "W113HL" + owner + strip, "W113HL" + owner + strip + slot, prefix,
        prefix + "W177HBI",   "W113HL"};
    assert(events == expected[fail]);
    std::cerr << events << '\n';
    denied = 0;
    installOk = true;
  }
  RenderLock::held = true;
  auto attempt = [&](WhiteFault fault, const std::string& suffix, bool sd = false) {
    whiteFault = fault;
    renderer.sd = sd;
    renderer.measured = 113;
    renderer.line = 23;
    events.clear();
    painted.clear();
    refreshes = publications = 0;
    XpUiRect box{};
    assert(xp_native_popup_band(reinterpret_cast<const uint8_t*>(FIRST), &box, 0, true, nullptr));
    assert(events == prefix + suffix);
    assert(!display.active && !publications && refreshes == (suffix.find('F') != std::string::npos));
    std::cerr << events << painted << '\n';
    whiteFault = WhiteFault::None;
    renderer.sd = false;
  };
  attempt(WhiteFault::Strip, "W177HB");
  attempt(WhiteFault::Inversion, "W177HB");
  attempt(WhiteFault::Generation, "W177HBID");
  attempt(WhiteFault::Transfer, "W177HBIFXD");
  attempt(WhiteFault::Pin, "");
  attempt(WhiteFault::End, "W177H");
  attempt(WhiteFault::Metrics, "", true);
  invalidate = true;
  loadedNull = false;
  attempt(WhiteFault::None, "W177H", true);
  assert(loadedNull);
  attempt(WhiteFault::None, "W177H");
  invalidate = false;
  reject = true;
  attempt(WhiteFault::None, "W177H");
  reject = false;
  for (auto result : {XP_FONT_SCREEN_FAILED, XP_FONT_SCREEN_RELOADED, XP_FONT_SCREEN_DEGRADED, XP_FONT_SCREEN_BOUND}) {
    admission = result;
    loads = 0;
    attempt(WhiteFault::None,
            result == XP_FONT_SCREEN_BOUND || result == XP_FONT_SCREEN_DEGRADED ? "W177HBIFD" : "W177H", true);
    assert(loads == 1 && !loadedNull);
  }
  attempt(WhiteFault::None, "W177HBIFD");
  attempt(WhiteFault::None, "W177HBIFD");
  renderer.line = 23;
}

static void replayChecks() {
  whiteChecks();
  toolbarRetry();
  actionReplay();
  transientReplay();
}
