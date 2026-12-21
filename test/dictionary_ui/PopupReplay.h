#pragma once

// The renderer observes the same recording calls as the geometry comparison.
static GfxRenderer renderer;
bool xp_font_screen_page_pixels(const XpLoadedFonts*, int32_t, const char*, uint8_t) { return true; }
void xp_ui_plan_drop(XpUiPlan* plan) { delete plan; }
static const char FIRST[] = "first";
static const char SECOND[] = "second";
static bool esp_ptr_in_drom(const void* p) { return p == FIRST || p == SECOND; }
struct Display {
  bool isInverted() const { return false; }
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

#include "replay.inc"

static void refresh(const GfxRenderer&) { ++refreshes; }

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
  widthOnReload = nullptr;
  admission = XP_FONT_SCREEN_BOUND;
}

struct ReaderPage {
  ReaderActionLabels labels{{FIRST, SECOND}, {70, 40}};
  unsigned saves = 0;
  static bool remember(void* p, const ReaderActionLabels& next) {
    auto& page = *static_cast<ReaderPage*>(p);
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
  assert(pending.submit({SECOND, box, 0, refresh}));
  assert(!pending.labels.messages[1] && !pending.saves && !publications && refreshes == 1);
  transferredRows = residentpanel::height();
  assert(pending.submit({SECOND, box, 0, refresh}));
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
}

static void replayChecks() {
  toolbarRetry();
  actionReplay();
  transientReplay();
}
