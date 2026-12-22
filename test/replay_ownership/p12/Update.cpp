#include <xp_simple_screen.h>
#include <xp_ui_updates.h>

#include "ProgressWindow.h"
static uint8_t data[16]{};
#include "fixture.inc"

extern "C" void note(const char*, int) {}
struct {
  bool supportsProgressWindow() { return true; }
  void abandonResidentText() { abort(); }
} display;
#include "window.inc"
AlignedMemRect GfxRenderer::alignedWindow(int x, int y, int w, int h) const {
  return screenRectToAlignedMemRect(LandscapeCounterClockwise, x, y, w, h, 32, 4);
}

static int logs, depth, lends, releases;
namespace BaseTheme {
void logProgressBar(int value, int total) {
  assert(value == 49 && total == 100);
  ++logs;
}
}  // namespace BaseTheme

struct SimpleBands {
  ListBandPresentation frame;
  int headerId = 0;
  XpUiPaint resources{};
  SimpleBands(GfxRenderer& r, const XpUiScene& s, XpUiPaint) : frame(r, s) {}
};
constexpr int updateLoan = 1;
struct Labels {
  const char *btn1, *btn2, *btn3, *btn4;
};
static constexpr int portMAX_DELAY = -1;
static void xSemaphoreTakeRecursive(int* mutex, int timeout) {
  assert(timeout == portMAX_DELAY && mutex == &depth);
  ++*mutex;
}
static void xSemaphoreGiveRecursive(int* mutex) {
  assert(mutex == &depth && depth == 2);
  --*mutex;
}
struct UpdateCanvas {
  GfxRenderer& renderer;
  int* resourceMutex = &depth;
  XpUiUpdateState painting{};
  XpUiUpdateFeedback next{};
  struct {
    XpUiListState list;
    ListBandPresentation::Receipt receipt;
    Labels footer;
  } completed{};
  std::unique_ptr<XpUiCommand[]> commands = std::make_unique<XpUiCommand[]>(4);
  uint16_t capacity = 4;
  ListBandPresentation::Receipt receipt{};
  Labels footer{};
  XpUiRect region{};
  uint32_t previous = 0;
  void prepareText() {
    assert(depth == 2);
    ++lends;
  }
  const char* screenTitle() { return "Updates"; }
  const char* headerSubtitle() { return nullptr; }
  const char* text(uint32_t) { return nullptr; }
  Labels hintLabels(int) { return {"Back", "", "", ""}; }
  XpUiRect progressRegion(const XpUiScene& scene) { return scene.commands[2].rect; }
  XpUiPaint rustResources() {
    return {this, nullptr, nullptr,
            [](void*, uint32_t h, uint32_t g) -> uint8_t { return h >= 0x80000001 && h <= 0x80000003 && g == 1; },
            [](void*, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) { assert(c->resource == 0x80000002); }};
  }
  static bool freeze(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  static bool describe(void*, const XpUiCommand&, SleepListLeaf&);
  bool prepareBands(ListBandPresentation&, const XpUiScene&, PresentationSource::Replay);
  void commit();
};
#include "update.inc"
extern "C" void xp_update_unlend(void*) {
  assert(depth == 2);
  ++releases;
}
void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void*, size_t, const XpUiScene* scene,
                                    const XpUiPaint*, void* operands) {
#include "prepare.inc"
  abort();
}
extern "C" SimpleBands* record(void*, const XpUiScene*);
extern "C" void check_progress();

static void visit(void* p, PresentationRows&) {
  assert(depth == 2 && lends == releases + 1);
  ++*static_cast<int*>(p);
}

int main() {
  check_progress();
  UpdateCanvas canvas{renderer};
  canvas.painting.kind = XP_UI_UPDATE_FONTS;
  auto* c = canvas.commands.get();
  c[0].kind = XP_UI_CLEAR;
  for (int i = 1; i < 4; ++i) {
    c[i].kind = XP_UI_BITMAP;
    c[i].generation = 1;
  }
  c[1].resource = 0x80000001;
  c[2].resource = 0x80000003;
  c[2].rect = {9, 1, 8, 2};
  c[2].font = 49;
  c[3].resource = 0x80000002;
  XpUiScene scene{c, nullptr, nullptr, 1, 4, 0, 0, XP_UI_FAST, 0};
  scenario = "install";
  assert(!record(&canvas, &scene) && !logs && !renderer.current);
  scenario.clear();
  std::unique_ptr<SimpleBands> first(record(&canvas, &scene));
  assert(first && !canvas.region.h && logs == 1);
  canvas.commit();
  auto& r = canvas.completed.receipt;
  auto& source = r.source;
  const auto previous = ListBandPresentation::previousProgress(renderer, r);
  assert(previous && source.owner == &canvas && source.replay);
  auto bounds = renderer.alignedWindow(9, 1, 8, 2);
  assert(bounds.valid && bounds.x == 8 && bounds.w == 16);
  canvas.previous = previous;
  data[5] = data[6] = 1;
  std::unique_ptr<SimpleBands> second(record(&canvas, &scene));
  assert(second && canvas.region.h == 2 && logs == 2);
  data[4] = 1;
  std::unique_ptr<SimpleBands> third(record(&canvas, &scene));
  assert(third && !canvas.region.h && logs == 3);
  data[4] = 0;
  c[2].rect.y = 0;
  std::unique_ptr<SimpleBands> moved(record(&canvas, &scene));
  assert(moved && !canvas.region.h && logs == 4);
  c[2].rect.y = 1;
  r.popups[0].kind = ListBandPresentation::Popup::Kind::Progress;
  assert(!ListBandPresentation::previousProgress(renderer, r));
  r.popups[0].kind = ListBandPresentation::Popup::Kind::Empty;

  depth = 1;
  int calls = 0;
  assert(source.withPresentationRows(visit, &calls));
  assert(calls == 1 && depth == 1 && lends == 1 && releases == 1);
  assert(!source.replay(&canvas, nullptr, nullptr, nullptr, false));
  assert(!source.replay(&canvas, visit, &calls, &output, false));
  auto stale = source;
  renderer.current = &stale;
  assert(!source.captureDetachedRows(output, true));
  renderer.current = &source;
  r.commands = 5;
  assert(!source.captureDetachedRows(output));
  r.commands = 0;
  assert(!source.captureDetachedRows(output, true));
  r.commands = 4;
  c[2].generation = 2;
  assert(!source.withPresentationRows(visit, &calls));
  c[2].generation = 1;
  scenario = "digest";
  assert(!source.withPresentationRows(visit, &calls));
  scenario.clear();
  deny = attempts + 1;
  assert(!source.captureDetachedRows(output));
  deny = attempts + 1;
  assert(!source.captureDetachedRows(output, true));
  assert(!output && calls == 1);
  assert(source.captureDetachedRows(output));
  output.reset();
  const int before = lends;
  canvas.painting.kind = XP_UI_UPDATE_SD;
  assert(source.captureDetachedRows(output, true));
  assert(lends == before);
  assert(depth == 1 && lends == releases && logs == 4);
  renderer.current = nullptr;
  canvas.commands.reset();
  depth = 0;
  assert(output.releasePixels() && output.prepare() && output.band(7, 1));
  assert(logs == 4);
  output.reset();
}
