#include <atomic>

#include "fixture.inc"

#define LOG_INF(...) ((void)0)
static std::atomic<uint32_t> fontTableGeneration{1};
static int hits, reads, visits;
struct {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
    operator std::array<const char*, 4>() const { abort(); }
  };
  Labels mapLabels(const char*, const char*, const char*, const char*) { abort(); }
} mappedInputManager;
extern "C" void note(const char*, int) {}
extern "C" void* record(const XpUiScene*);
extern "C" void restore(void*);
extern "C" void leave(void*);
extern "C" bool cached(void*);
extern "C" uint8_t xp_app_home_sleep_operand(void*, const XpUiCommand*, XpAppHomeBandLeaf* leaf, XpHomeSleepArt*) {
  leaf->text = "public.bmp";
  return XP_APP_HOME_BAND_RESIDENT;
}
static bool xp_app_home_record_art(void* ctx, const XpHomeSleepArt*, const char* path, XpUiRect screen,
                                   const XpUiCommand*, XpUiRect clip, XpUiPlan*, uint8_t angle) {
  assert(screen.w == 32 && screen.h == 24 && angle == 1 && !strcmp(path, "public.bmp"));
  assert(clip.x == 2 && renderer.clip[0] == 2);
  if (ctx && cached(ctx))
    ++hits;
  else
    ++reads;
  return scenario != "cover";
}
static void visit(void*, PresentationRows&) { ++visits; }
static bool restorePopupUnderlay(GfxRenderer&, const PresentationSource* source) {
  auto& r = *reinterpret_cast<const Receipt*>(source);
  for (auto& p : r.popups) assert(p.kind == ListBandPresentation::Popup::Kind::Empty);
  return source->withPresentationRows(visit, nullptr);
}
#include "home.inc"

int main() {
  static_assert(sizeof(Receipt) == 72);
  XpUiCommand commands[2]{};
  commands[0].kind = XP_UI_CLEAR;
  commands[1].kind = XP_UI_BITMAP;
  commands[1].generation = commands[1].resource = 1;
  XpUiScene scene{commands, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0};
  for (auto failure : {"install", "cover"}) {
    scenario = failure;
    assert(!record(&scene) && !renderer.current && !renderer.clip[0]);
  }
  scenario.clear();
  auto* owner = record(&scene);
  assert(owner);
  auto& r = *reinterpret_cast<const Receipt*>(renderer.current);
  auto& s = r.source;
  assert(s.owner == owner && s.replay);
  auto stale = s;
  renderer.current = &stale;
  assert(!s.captureDetachedRows(output, true));
  renderer.current = &s;
  assert(!s.replay(&stale, visit, nullptr, nullptr, false));
  assert(!s.replay(owner, visit, nullptr, &output, true));
  assert(!s.replay(owner, nullptr, nullptr, nullptr, false));
  assert(s.withPresentationRows(visit, nullptr) && visits == 1 && hits == 4 && reads == 0);
  using Kind = ListBandPresentation::Popup::Kind;
  r.popups[0].kind = Kind::Message;
  r.popups[0].message = ROM;
  r.popups[1].kind = Kind::Progress;
  r.popups[1].value = 75;
  for (auto failure : {"digest", "cover"}) {
    scenario = failure;
    restore(owner);
    assert(visits == 1 && !renderer.clip[0]);
    assert(r.popups[0].kind == Kind::Message && r.popups[0].message == ROM);
    assert(r.popups[1].kind == Kind::Progress && r.popups[1].value == 75);
  }
  scenario.clear();
  restore(owner);
  assert(visits == 2 && r.popups[0].kind == Kind::Empty && r.popups[1].kind == Kind::Empty);
  deny = attempts + 1;
  assert(!s.captureDetachedRows(output) && !output);
  deny = attempts + 1;
  assert(s.captureDetachedRows(output, true) && !output.canReleasePixels() && reads == 1);
  output.reset();
  assert(s.captureDetachedRows(output, true) && output.releasePixels() && reads == 2);
  leave(owner);
  assert(!renderer.current && !stale.withPresentationRows(visit, nullptr));
  assert(output.prepare() && output.band(7, 1) && reads == 3);
  output.reset();
}
