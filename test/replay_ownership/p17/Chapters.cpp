#include <xp_simple_screen.h>

#include <cstring>
#include <vector>

#include "fixture.inc"

#define LOG_INF(tag, format, bands) note(format, bands)
static std::vector<std::string> seen;
extern "C" void note(const char* s, int) { seen.emplace_back(s); }
static bool saw(const char* s) { return std::count(seen.begin(), seen.end(), s) != 0; }
struct BaseTheme {
  static void drawHintLabel(GfxRenderer& r, int, const char* label, int, int, int, int) {
    assert(r.clip[0] == 2);
    note(label);
  }
};
struct SimpleBands {
  ListBandPresentation frame;
  uint32_t headerId = 0;
  SimpleBands(GfxRenderer& r, const XpUiScene& s, XpUiPaint) : frame(r, s) {}
};
#include "labels.inc"
#include "simple.inc"

// The recorder keeps lengths while the font generation matches.
static constexpr uint32_t FONTS = 0x00010007;
static int measured;
void ListBandPresentation::measure(XpChapterCuts& cuts, const XpUiScene& scene) {
  const bool kept = cuts.generation == FONTS;
  for (unsigned i = 1; i < scene.command_count; ++i) {
    const auto& c = scene.commands[i];
    if (c.kind != XP_UI_TEXT_HANDLE || c.resource >= XP_UI_XTC_TITLE) continue;
    auto& length = cuts.lengths[c.resource - cuts.first];
    if (kept && length) continue;
    ++measured;
    length = uint16_t(40 + c.resource);
  }
  cuts.generation = FONTS;
  cuts.font = 5;
  cuts.width = 100;
  cuts.style = 1;
}

extern "C" const char* label(const void*, uint32_t handle) {
  if (scenario == "label" && handle == 2) return nullptr;
  switch (handle) {
    case 1:
      return "First";
    case 2:
      return "Second";
    case 3:
    case 4:
      return "Unnamed";
    case XP_UI_XTC_TITLE:
      return ROM;
    case XP_UI_XTC_FOOTER:
      return "Back";
    default:
      return nullptr;
  }
}
extern "C" void published() {
  assert(!renderer.current);  // The bank with the last receipt is free here.
  note("publish");
}
extern "C" void refresh(uint8_t kind) {
  assert(kind == XP_UI_FAST && !renderer.current);
  note("refresh");
}
extern "C" uint8_t* allocate(size_t bytes) {
  assert(bytes == 6 * sizeof(XpUiCommand));
  return permit() ? new uint8_t[bytes] : nullptr;
}
extern "C" void release(uint8_t* p) { delete[] p; }
extern "C" void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* cuts, size_t, const XpUiScene* scene,
                                               const XpUiPaint* paint, void* binding) {
  assert(screen == XP_SIMPLE_XTC_CHAPTERS);
  return prepareXtcChapters(*scene, *static_cast<const SimpleBinding*>(binding), paint->context,
                            const_cast<void*>(cuts));
}

extern "C" void* frame();
extern "C" void leave(void*);
extern "C" bool draw(void*, const XpUiCommand*, size_t, size_t, XpChapterCuts*);
extern "C" const XpUiCommand* commands(void*);
extern "C" void* bank(void*, size_t);
static void visit(void* count, PresentationRows&) { ++*static_cast<int*>(count); }

static std::array<XpUiCommand, 6> rows(uint32_t first = 1) {
  std::array<XpUiCommand, 6> list{};
  list[0].kind = XP_UI_CLEAR;
  for (unsigned i = 1; i < 6; ++i) {
    auto& c = list[i];
    c.kind = i == 5 ? XP_UI_HINT_TEXT : XP_UI_TEXT_HANDLE;
    c.resource = i < 4 ? first + i - 1 : i == 4 ? XP_UI_XTC_TITLE : XP_UI_XTC_FOOTER;
    c.generation = 1;
    c.font = 5;
    c.style = 1;
    c.rect.w = 100;
    c.max_lines = 1;
  }
  return list;
}

static void checkCuts(void* owner) {
  XpChapterCuts before{};
  auto list = rows();
  seen.clear();
  assert(draw(owner, list.data(), 6, 0, &before) && !before.generation && before.stride == 1 && measured == 3);
  assert(renderer.current == bank(owner, 1));
  const auto at = [](const char* s) { return std::find(seen.begin(), seen.end(), s) - seen.begin(); };
  assert(at("publish") < at("refresh") && at("refresh") < at("XtcReaderChapterSelection bands=%u"));
  assert(saw("First") && saw("Second") && saw("Unnamed") && saw("ROM") && saw("Back"));
  assert(std::count(seen.begin(), seen.end(), "stamp") == 1);  // The title. Rows use the measured text path.
  const auto* saved = commands(owner);
  assert(saved[0].text_start == 7 && saved[0].text_len == 1);
  assert(saved[1].text_len == 41 && saved[2].text_len == 42 && !saved[3].text_len && !saved[4].text_len &&
         !saved[5].text_len);

  // A selection move keeps both named rows, and moves the receipt.
  assert(draw(owner, list.data(), 6, 1, &before) && renderer.current == bank(owner, 0));
  assert(before.generation == FONTS && before.first == 1 && before.font == 5 && before.width == 100 &&
         before.style == 1 && before.lengths[0] == 41 && before.lengths[1] == 42 && !before.lengths[2]);
  assert(measured == 4);

  // Another first row breaks the generation, so nothing is reused.
  list = rows(2);
  assert(draw(owner, list.data(), 6, 0, &before) && before.first == 1 && measured == 7);

  // Without file metrics no length survives.
  scenario = "metrics";
  seen.clear();
  assert(draw(owner, list.data(), 6, 1, &before) && before.generation == FONTS && measured == 7);
  assert(std::count(seen.begin(), seen.end(), "stamp") == 4);
  assert(!commands(owner)[0].text_len && !commands(owner)[1].text_len);
  scenario.clear();
  assert(draw(owner, list.data(), 6, 0, &before) && !before.generation && measured == 10);
}

// A refused draw must not publish hits, refresh, or keep the old receipt.
static void checkFailures(void* owner) {
  XpChapterCuts before{};
  const auto list = rows();
  for (unsigned side : {1u, 0u}) {
    assert(draw(owner, list.data(), 6, side ^ 1, &before) && renderer.current == bank(owner, side));
    for (auto failure : {"install", "label", "allocate"}) {
      seen.clear();
      scenario = failure;
      if (scenario == "allocate") deny = attempts + 1;
      assert(!draw(owner, list.data(), 6, side, &before) && !renderer.current);
      assert(!saw("publish") && !saw("refresh"));
      scenario.clear();
    }
    assert(draw(owner, list.data(), 6, side, &before) && !before.generation);
  }
  // Another screen's receipt is neither read nor forgotten.
  PresentationSource other{&before, nullptr};
  renderer.current = &other;
  bool same = false;
  auto* second = frame();
  leave(second);
  same = renderer.current == &other;
  assert(same);
  renderer.current = nullptr;
  assert(draw(owner, list.data(), 6, 0, &before) && !before.generation);
}

static void checkReplay(void* owner) {
  int visits = 0;
  auto& source = *const_cast<PresentationSource*>(renderer.current);
  assert(source.owner == &source && source.replay);
  auto stale = source;
  renderer.current = &stale;
  assert(!source.withPresentationRows(visit, &visits) && !source.captureDetachedRows(output, true));
  renderer.current = &source;
  assert(!source.replay(nullptr, visit, &visits, nullptr, false));
  assert(!source.replay(&source, visit, &visits, &output, true));
  assert(!source.replay(&source, nullptr, nullptr, nullptr, false));
  assert(source.withPresentationRows(visit, &visits) && visits == 1);
  assert(source.captureDetachedRows(output) && !output.canReleasePixels());
  output.reset();

  // The receipt must agree with the saved command count.
  auto& receipt = *reinterpret_cast<ListBandPresentation::Receipt*>(&source);
  --receipt.commands;
  assert(!source.withPresentationRows(visit, &visits) && !source.captureDetachedRows(output, true) && !output);
  ++receipt.commands;

  // No memory for the copy refuses the request.
  seen.clear();
  deny = attempts + 1;
  assert(!source.captureDetachedRows(output, true) && !output && !saw("verify"));
  // A copy that cannot be captured falls back to one frozen picture.
  deny = attempts + 2;
  assert(source.captureDetachedRows(output, true) && output && !output.canReleasePixels());
  output.reset();
  scenario = "digest";
  assert(!source.captureDetachedRows(output, true) && !output && !source.withPresentationRows(visit, &visits));
  scenario.clear();
  assert(visits == 1);

  // The hint kind is rewritten only in the copy.
  assert(source.captureDetachedRows(output, true) && output.canReleasePixels() && output.releasePixels());
  assert(commands(owner)[5].kind == XP_UI_HINT_TEXT);
}

int main() {
  static_assert(sizeof(ListBandPresentation::Receipt) == 72);
  auto* owner = frame();
  checkCuts(owner);
  checkFailures(owner);
  checkReplay(owner);
  leave(owner);
  assert(!renderer.current);
  // The detached copy outlives the picker.
  seen.clear();
  assert(output.prepare() && output.band(7, 1) && saw("First") && saw("Back"));
  output.reset();
}
