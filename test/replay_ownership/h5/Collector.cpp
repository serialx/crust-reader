#include "Fixture.h"

using Frame = ListBandPresentation;
extern "C" bool h5_prepare(Frame*, const Target*, const int32_t*, const XpUiCommand*, uint16_t, DetachedRows*, size_t,
                           uint8_t, uint32_t);
extern "C" bool h5_stamp(Frame*, const XpUiCommand*, XpUiRect);

static uint8_t valid(void*, uint32_t handle, uint32_t generation) {
  trace << " validate " << handle << "/" << generation;
  return generation == 17 && !(input.fault == Fault::Stale && handle == 9);
}
static void paint(void* raw, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
  auto& f = *static_cast<Frame*>(raw);
  const std::array<int, 4> box{clip.x, clip.y, clip.w, clip.h};
  CHECK(active && f.renderer.clip == box);
  trace << " paint " << c->resource << " at " << c->rect.x << " width " << width << " clip " << clip.x << " " << clip.y
        << " " << clip.w << " " << clip.h;
  if (input.fault == Fault::ScanGeneration && !pinned && c->resource == 7) ++fontTableGeneration;
  if (input.fault == Fault::Leaf) xp_ui_plan_refuse(f.listPlan.get());
  XpUiCommand fill{.rect = c->rect, .kind = XP_UI_FILL};
  fill.rect.w = static_cast<int16_t>(width);
  xp_ui_plan_shape(f.listPlan.get(), &fill, {clip.x, clip.y, clip.x + clip.w, clip.y + clip.h}, f.target.orientation);
}
static void release(void* raw) {
  CHECK(static_cast<Frame*>(raw)->renderer.clip == original);
  trace << " release";
}
static bool freeze(void*, Frame& f, const XpUiCommand& c, XpUiRect clip) {
  return f.stamp(paint, &f, c, clip, release);
}

extern "C" void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** ops) {
  rows->take(*owner, *ops);
}
extern "C" bool h5_scratch(Frame* f) {
  if (!f->scratch) f->scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  return f->scratch != nullptr;
}
extern "C" void h5_resource(Frame* f, const XpUiCommand* c) { trace << " found " << (c ? c - f->scene.commands : -1); }
extern "C" bool h5_create(Frame* f, size_t bytes) {
  f->listPlan.reset(create(f->target.width, f->target.height, bytes));
  return f->listPlan != nullptr;
}
extern "C" bool h5_scene(Frame* f, bool standalone) {
  const XpUiRecorder recorder{
      f, [](void* raw, uint32_t id, uint32_t generation) { return valid(raw, id, generation) != 0; },
      [](void* raw, XpUiPlan*, const XpUiCommand* c, XpUiRect clip, const uint8_t* text, size_t) {
        auto* frame = static_cast<Frame*>(raw);
        if (c->kind == XP_UI_TEXT) return frame->text(*c, clip, reinterpret_cast<const char*>(text));
        return h5_stamp(frame, c, clip);
      },
      &f->preview};
  bool truncated = false;
  GfxRenderer::RecordScope scope(f->renderer, *f->listPlan);
  return record(f->listPlan.get(), &f->scene, f->target.orientation, f->target.clip, &recorder,
                standalone ? &truncated : nullptr);
}
extern "C" XpScreenPixels h5_load(Frame* f, uint8_t mode, bool lend) {
  return load(mode, lend ? f->listPlan.get() : nullptr);
}
extern "C" void h5_discard(Frame* f) {
  f->preview = {};
  f->listPlan.reset();
}
extern "C" void h5_invalidate_rows(Frame* f) {
  if (f->rowCuts) f->rowCuts->invalidate();
}
extern "C" void h5_clear_title(Frame* f) {
  if (f->homeTitle) *f->homeTitle = {};
}
extern "C" void h5_chapter(Frame* f, uint32_t generation) {
  if (!f->chapterCuts) return;
  f->chapterCuts->generation = generation;
  f->chapterCuts = nullptr;
}
extern "C" bool h5_ready(Frame* f) { return xp_ui_plan_ready(f->listPlan.get()); }
extern "C" bool h5_first(Frame* f, uint32_t generation) {
  f->fontGeneration = generation;
  return f->paintRows(f->strip(), residentpanel::first(), residentpanel::firstRows());
}
extern "C" XpUiRect h5_clip(Frame* f, XpUiRect clip) {
  auto [x, y, w, h] = f->renderer.getClipRect();
  f->renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  return {int16_t(x), int16_t(y), int16_t(w), int16_t(h)};
}
extern "C" void h5_paint(Frame* f, const XpUiCommand* c, XpUiRect clip) { paint(f, &f->target, c, clip); }
extern "C" void h5_release(Frame* f) { release(f); }

struct Result {
  bool ok;
  size_t bytes;
  std::string events;
  bool operator==(const Result&) const = default;
};

static Result run(bool rust) {
  fontTableGeneration = 17;
  width = 113;
  pinned = false;
  trace.str("");
  const XpUiCommand commands[]{
      {.kind = XP_UI_CLEAR},
      {.rect = {10, 20, 300, 80}, .resource = 7, .kind = XP_UI_CLIP},
      {.rect = {4, 6}, .kind = XP_UI_TRANSLATE},
      {.rect = {12, 25, 50, 20}, .resource = 7, .generation = 17, .kind = XP_UI_BITMAP},
      {.rect = {0, 900, 100, 50}, .kind = XP_UI_CLIP},
      {.resource = 9, .generation = 17, .kind = XP_UI_PAGE},
      {.kind = XP_UI_POP},
      {.kind = XP_UI_POP},
      {.kind = XP_UI_POP},
      {.rect = {10, 110, 50, 20}, .resource = 8, .generation = 17, .kind = XP_UI_TEXT_HANDLE},
      {.rect = {10, 130, 50, 20}, .text_len = 3, .kind = XP_UI_TEXT},
  };
  const uint8_t text[] = "end";
  static constexpr DetachedRows::Operations ops{[](void*, int, int) -> const uint8_t* { std::abort(); },
                                                [](void*) { trace << " release-parent"; },
                                                nullptr,
                                                nullptr,
                                                nullptr,
                                                [](void*) { return input.underlay; }};
  DetachedRows rows;
  if (input.underlay) rows.adopt(&input, ops);
  Frame f;
  f.raster = input.target.raster;
  if (input.noCaches) {
    f.rowCuts = f.chapterCuts = nullptr;
    f.homeTitle = nullptr;
  }
  const unsigned skip = f.raster || input.missingClear ? 1 : 0;
  f.scene.commands = input.missingCommands ? nullptr : commands + skip;
  f.scene.command_count = input.empty ? 0 : std::size(commands) - skip;
  f.scene.text = text;
  f.scene.text_len = sizeof(text);
  if (input.slots) {
    f.planCapacity = 2;
    f.popupPlans = std::make_unique<Frame::OwnedPlan[]>(2);
    f.popupPlans[0].reset(xp_ui_plan_create(residentpanel::width(), residentpanel::height(), 24576));
  }
  const size_t existing = f.popupPlans ? xp_ui_plan_bytes(f.popupPlans[0].get()) : 0;
  f.accountUnderlay(rows.planBytes());
  bool ok;
  if (rust) {
    XpPageTarget page{};
    f.renderer.pageTarget(page);
    f.target = page.glyphs;
    const int32_t panel[]{residentpanel::width(), residentpanel::height(), residentpanel::stride()};
    ok = h5_prepare(&f, &input.target, panel, f.scene.commands, f.scene.command_count, &rows, existing, f.planCapacity,
                    input.lookup);
    CHECK(!rows);
  } else {
    ok = f.collect({.resource_valid = valid}, input.target.allowInversion);
    if (ok) {
      h5_resource(&f, f.collectedResource(input.lookup));
      ok = f.freezeResources(freeze, &f);
    }
    rows.reset();
  }
  trace << " rows " << f.rows.valid << " title " << f.title.resource << " chapter " << f.chapters.generation
        << " attached " << (f.chapterCuts != nullptr);
  return {ok, f.planBytes(), trace.str()};
}

static Result compare(Case test, bool expected) {
  input = test;
  const auto native = run(false);
  const auto rust = run(true);
  if (native.ok != expected || native != rust) {
    std::fprintf(stderr, "expected %d\nnative %d %zu %s\nrust %d %zu %s\n", expected, native.ok, native.bytes,
                 native.events.c_str(), rust.ok, rust.bytes, rust.events.c_str());
    std::abort();
  }
  return native;
}
int main() {
  const auto base = compare({}, true);
  CHECK(base.events.find("validate 7/17 validate 9/17 validate 8/17") != std::string::npos);
  CHECK(base.events.find("paint 7 at 16 width 113 clip 10 20 300 80 release") != std::string::npos);
  CHECK(base.events.find("paint 9") == std::string::npos);
  CHECK(base.events.find("paint 8 at 10 width 113 clip 2 3 470 525 release text end") != std::string::npos);
  compare({.admission = XP_FONT_SCREEN_FAILED}, false);
  compare({.admission = XP_FONT_SCREEN_RESIDENT, .outerMetrics = true}, true);
  const auto degraded = compare({.admission = XP_FONT_SCREEN_DEGRADED}, true);
  CHECK(degraded.events.ends_with("rows 0 title 0 chapter 0 attached 0"));
  compare({.admission = XP_FONT_SCREEN_DEGRADED, .noCaches = true}, true);
  const auto reload = compare({.admission = XP_FONT_SCREEN_RELOADED}, true);
  CHECK(reload.events.find("bind drop create 24576 pin") != std::string::npos);
  CHECK(reload.events.find("paint 7 at 16 width 177") != std::string::npos);
  CHECK(reload.events.find("end first 480 48 gen 18") != std::string::npos);
  for (auto fault : {Fault::Scratch, Fault::Scan, Fault::ScanGeneration, Fault::Stale, Fault::First})
    compare({.fault = fault}, false);
  for (auto fault : {Fault::RetryPlan, Fault::Pin, Fault::End, Fault::RetryGeneration})
    compare({.admission = XP_FONT_SCREEN_RELOADED, .fault = fault}, false);
  const auto prefix = compare({.fault = Fault::Leaf}, true);
  CHECK(prefix.events.find("truncated bind first") != std::string::npos);
  compare({.fault = Fault::Leaf, .target = {.raster = true}}, false);
  compare({.target = {.raster = true}}, true);
  for (auto target : {Target{.width = 0}, Target{.height = 0}, Target{.stride = 1}, Target{.plane = 1},
                      Target{.strip = 1}, Target{.scanning = 1}, Target{.band = false}, Target{.inverted = true}})
    compare({.target = target}, false);
  compare({.target = {.inverted = true, .allowInversion = true}}, true);
  compare({.empty = true}, false);
  compare({.missingClear = true}, false);
  compare({.missingCommands = true}, false);
  for (auto id : {8u, 9u, 10u}) compare({.lookup = id}, true);
  for (bool slots : {false, true}) {
    const size_t used = compare({.slots = slots}, true).bytes;
    for (size_t total : {24575, 24576, 24577}) {
      const auto result = compare({.underlay = total - used, .slots = slots}, total <= 24576);
      if (result.ok) CHECK(result.bytes == total);
    }
    compare({.admission = XP_FONT_SCREEN_RELOADED, .underlay = 24576 - used, .slots = slots}, true);
  }
  for (size_t used : {24575, 24576, 24577}) compare({.underlay = used}, false);
  std::printf("List collection and admission matched, standalone plan %zu bytes\n", base.bytes);
}
