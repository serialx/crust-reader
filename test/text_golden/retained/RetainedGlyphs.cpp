#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIIcon.h>
#include <I18nKeys.h>
#include <Memory.h>
#include <PreparedGfxTarget.h>
#include <PreparedScreenText.h>
#include <PresentationSource.h>
#include <ResidentPanelGeometry.h>
#include <builtinFonts/all.h>
#include <fontIds.h>
#include <xp_hal.h>

#include <cassert>
#include <fstream>
#include <map>
#include <set>
#include <span>
#include <string_view>
#include <tuple>

#include "SdGlyphGuard.h"
#include "Trace.h"
#include "activities/reader/DefinitionBand.h"
#include "activities/util/ViewerHints.h"
#include "components/HeaderBackTapTarget.h"
#include "components/HeaderPaint.h"
#include "components/PreparedHeader.h"
#include "components/UIScale.h"
#include "components/icons/headerIcons.h"

namespace fui = freeink::ui;
#include "HeaderFixtureHardware.h"
#include "clock_methods.inc"

HalDisplay display;
GfxRenderer renderer(display);
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

namespace {
using Bytes = std::vector<uint8_t>;
struct Page {
  Bytes arena;
  std::span<const uint8_t> sourceBytes() const { return arena; }
};
struct Slot {
  std::string headword;
  std::vector<std::unique_ptr<Page>> pages;
  int totalPages() const { return pages.size(); }
};
struct DefinitionPayload {
  Slot slots[1];
  static const DefinitionPayload& get(const XpDefinitionPayloadStorage* storage) {
    return *reinterpret_cast<const DefinitionPayload*>(storage->words[0]);
  }
  std::unique_ptr<Page> bandPlainPage(GfxRenderer&, int, int) const { std::abort(); }
};
DefinitionPayload payload;
constexpr const char* label = "fi 한 אב";
constexpr const char* title = "fi 한 אב very long text to force truncation and wrapping with a hidden suffix";
XpAppText view(const char* s) { return {reinterpret_cast<const uint8_t*>(s), strlen(s)}; }
std::string string(XpAppText value) { return {reinterpret_cast<const char*>(value.data), value.len}; }

struct {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) { return {a, b, c, d}; }
} mappedInput;
struct {
  void drawButtonHints(GfxRenderer& r, const char* a, const char* b, const char* c, const char* d) {
    drawBaseHints(r, a, b, c, d);
  }
} GUI;
}  // namespace
#define tr(key) (StrId::key == StrId::STR_BACK ? label : title)
#include "owners.inc"
#undef tr

// The page of app/viewer/page.rs with the hints of ViewerHints.cpp.
extern "C" {
void* xp_test_viewer_page(const XpGlyphTarget*, const int32_t* area, bool gray, bool absolute, uint8_t packing);
bool xp_test_viewer_page_paint(void*, const XpGlyphTarget*, uint8_t pass);
bool xp_viewer_page_write(void*, uint32_t, const uint8_t*, size_t);
void xp_viewer_page_image(const void*, const XpGlyphTarget&, uint8_t pass);
uint8_t* xp_viewer_page_edge(void*, uint8_t pass);
void xp_viewer_page_release(void*);
}
class ViewerImage {
 public:
  // The host HAL has no absolute grayscale.
  ViewerImage(int x, int y, int width, int height, bool gray) : gray(gray) {
    XpPageTarget target{};
    renderer.pageTarget(target, false);
    const int32_t area[] = {x, y, width, height};
    page = xp_test_viewer_page(&target.glyphs, area, gray, false, !gray);
    assert(page);
  }
  ~ViewerImage() { xp_viewer_page_release(page); }
  bool write(uint32_t op, const uint8_t* bytes, size_t len) { return xp_viewer_page_write(page, op, bytes, len); }
  bool captureHints(uint8_t flags) {
    return viewer::captureHints({page, residentpanel::stride(), residentpanel::height(), flags, !gray, false});
  }
  // False if the page is not complete.
  bool paint(const XpGlyphTarget& target) { return xp_test_viewer_page_paint(page, &target, 0); }

 private:
  void* page;
  bool gray;
};

extern "C" {
void guard_init(const XpLoadedFonts* const*, int32_t, int32_t);
void guard_present(XpAppText, XpAppText, bool);
void xp_test_screen_glyphs(void (*)(int32_t, uint8_t, uint32_t, bool));
}

namespace {
using Key = std::tuple<int32_t, uint8_t, uint32_t>;
std::map<void*, std::pair<int, uint8_t>> faces;
std::set<Key> admitted;
struct Requests {
  size_t total = 0;
  size_t missing = 0;
};
std::map<Key, Requests> painted;
const char* phase;
bool warm;
size_t errors;
void rebind() {
  const auto before = fontTableGeneration.load();
  faces.clear();
  admitted.clear();
  constexpr int32_t ids[] = {SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID};
  const auto* fonts = renderer.getFontMap().raw();
  assert(xp_sd_bind_ui(fonts, "Guard", ids));
  assert(fontTableGeneration.load() != before);
  // Incidental cache hits do not belong to this producer.
  if (warm) {
    xp_font_prewarm_text(fonts, UI_10_FONT_ID, "fi", 1, 0);
    xp_font_prewarm_text(fonts, UI_12_FONT_ID, "fi", 2, 0);
  }
  for (int id : ids) {
    for (auto style : {EpdFontFamily::REGULAR, EpdFontFamily::BOLD}) {
      auto* ctx = renderer.getFontMap().data(id, style)->glyphMissCtx;
      assert(ctx);
      faces[ctx] = {id, style};
    }
  }
}
void trace(int32_t id, uint8_t style, uint32_t cp, bool pixel) {
  // guard_batch sees the final SD keys, including substitutions added by the pool.
  if (!pixel) return;
  Key key{id, style, cp};
  auto& requests = painted[key];
  ++requests.total;
  if (!admitted.count(key)) {
    ++requests.missing;
    ++errors;
  }
}
void check() {
  assert(!painted.empty());
  size_t requests = 0;
  for (const auto& [key, count] : painted) requests += count.total;
  printf("%s admitted=%zu painted=%zu generation=%u\n", phase, admitted.size(), requests, fontTableGeneration.load());
  for (const auto& [key, count] : painted) {
    auto [font, style, cp] = key;
    printf("%s %d/%u U+%04X %s %zu/%zu\n", phase, font, style, cp, count.missing ? "missing" : "ok", count.missing,
           count.total);
  }
  painted.clear();
}

Bytes wire(const char* word) {
  Bytes data(2048);
  XpPageBuilder builder{};
  assert(!xp_page_builder_init(&builder, data.data(), data.size()));
  const uint16_t offset = 0;
  const int16_t x = 4;
  const uint8_t style = 0;
  const uint32_t sources[] = {0, static_cast<uint32_t>(strlen(word))};
  XpParaBlock block{};
  const XpParaSpan ruby{};
  XpParaLine line{};
  line.text = {reinterpret_cast<const uint8_t*>(word), static_cast<uint32_t>(strlen(word) + 1)};
  line.block = &block;
  line.offsets = &offset;
  line.positions = &x;
  line.styles = &style;
  line.sources = sources;
  line.ruby = &ruby;
  line.count = 1;
  assert(!xp_page_builder_line(&builder, 5, 9, &line));
  size_t n = 0;
  assert(!xp_page_builder_finish(&builder, &n));
  data.resize(n);
  return data;
}
std::map<std::string, std::string> dictionary;
PresentationSource published;
DetachedRows rows;
XpDisplaySource* source;
Bytes displayed(HalDisplay::BUFFER_SIZE);
}  // namespace

extern "C" void guard_batch(void* face, const uint32_t* cps, size_t n) {
  if (faces.empty()) return;
  auto [id, style] = faces.at(face);
  for (size_t i = 0; i < n; ++i) admitted.emplace(id, style, cps[i]);
}
extern "C" uint8_t* guard_alloc(uint8_t, size_t n) { return static_cast<uint8_t*>(malloc(n)); }
extern "C" void guard_free(uint8_t, uint8_t* p) { free(p); }
extern "C" XpAppText guard_translate(uint16_t) { return view(label); }
extern "C" void guard_draw(const XpUiCommand* c, XpUiRect clip, XpAppText s) {
  renderer.drawUiText(*c, clip, string(s).c_str());
}
extern "C" int32_t guard_width(XpAppText text, int32_t font, uint8_t style) {
  return renderer.getTextWidth(font, string(text).c_str(), static_cast<EpdFontFamily::Style>(style));
}
extern "C" int32_t guard_height(int32_t font) { return renderer.getLineHeight(font); }
extern "C" void guard_footer(const XpAppText* labels) {
  drawBaseHints(renderer, string(labels[0]).c_str(), string(labels[1]).c_str(), string(labels[2]).c_str(),
                string(labels[3]).c_str());
}
extern "C" uint8_t xp_native_render_target(XpPageTarget* target) {
  renderer.pageTarget(*target, false);
  return 1;
}
extern "C" void guard_strip(uint8_t* data, uint16_t first, uint16_t count) {
  if (data)
    renderer.beginStripTarget(data, first, count);
  else
    renderer.endStripTarget();
}
extern "C" void guard_log(uint8_t, XpAppText, XpAppText s) { fprintf(stderr, "%s\n", string(s).c_str()); }
extern "C" void guard_lookup(void* storage, XpAppText query) {
  auto it = dictionary.find(string(query));
  assert(it != dictionary.end());
  *static_cast<uintptr_t*>(storage) = reinterpret_cast<uintptr_t>(&*it);
}
extern "C" uint8_t guard_result(XpDefinitionPayloadStorage* storage, void* lookup, XpAppTextSink sink, void* ctx,
                                uint8_t* html) {
  auto& entry = *reinterpret_cast<const decltype(dictionary)::value_type*>(*static_cast<uintptr_t*>(lookup));
  auto& slot = payload.slots[0];
  slot.headword = entry.first;
  auto data = wire(entry.second.c_str());
  auto page = std::make_unique<Page>();
  page->arena.resize(4096);
  XpPageInfo info{};
  assert(!xp_page_decode(data.data(), data.size(), 0, page->arena.data(), page->arena.size(), &info));
  page->arena.resize(info.arena_size);
  slot.pages.push_back(std::move(page));
  storage->words[0] = reinterpret_cast<uintptr_t>(&payload);
  *html = 0;
  return sink(ctx, view(slot.headword.c_str()));
}
extern "C" uint8_t guard_source(XpDisplaySource* s) {
  source = s;
  return 1;
}
extern "C" void guard_refresh(uint8_t) {
  assert(source);
  for (int y = 480; y >= 0; y -= 80) {
    const int n = std::min(80, 528 - y);
    assert(!source->paint(source->ctx, source->scratch, y, n));
    memcpy(displayed.data() + y * 99, source->scratch, n * 99);
  }
}
extern "C" void xp_native_replay_publish(void* owner, PresentationSource::Replay replay) {
  published = {owner, replay};
}
extern "C" void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
// Only a dialog over the page asks for these.
extern "C" const PresentationSource* xp_native_recorded_source() { std::abort(); }
extern "C" const PresentationSource* xp_native_sleep_displayed() { std::abort(); }
extern "C" void freeink_x3_abandon_band() { std::abort(); }
extern "C" void guard_detach() {
  check();
  phase = "detach";
  assert(published.replay && !source);
  // The packed page is locked only for this first capture.
  assert(published.replay(published.owner, nullptr, nullptr, &rows, true) && rows);
  check();
}

namespace {
void dictionaryCase(bool result) {
  dictionary.emplace(title, "fire");
  auto data = wire("fire");
  guard_present({data.data(), data.size()}, view(title), result);
  {
    // Portrait maps logical y to physical x. Only the page word reaches this region.
    bool ink = false;
    for (int row = 528 - 120; row < 528 - 10; ++row) {
      for (int x = 88; x < 144; x += 8) ink |= displayed[row * 99 + x / 8] != 255;
    }
    assert(ink && "blank dictionary page");
  }
  // Revoke the page and face loans before asking the detached owner for pixels.
  payload = {};
  dictionary.clear();
  rebind();
  for (int pass = 0; pass < 2; ++pass) {
    if (pass) {
      phase = "repeat";
      rows.releasePixels();
      assert(rows.prepare());
      check();
    }
    sdGuard::forbidReads(true);
    for (int y = 0; y < 528; y += 80) {
      const int count = std::min(80, 528 - y);
      auto* pixels = rows.band(y, count);
      assert(pixels && !memcmp(pixels, displayed.data() + y * 99, count * 99));
    }
    sdGuard::forbidReads(false);
    assert(painted.empty());
  }
  DetachedRows().swap(rows);
}

// Exercise the actual decoder and resident sink together. A successful PNG decode
// alone does not guarantee that the optional packed output was accepted.
bool viewerPng(const char* path) {
  std::ifstream file(path, std::ios::binary);
  struct Context {
    Bytes png;
    ViewerImage* out;
  } context{Bytes(std::istreambuf_iterator<char>(file), {}), nullptr};
  auto read = [](void* raw, uint32_t offset, uint8_t* dest, size_t len) -> size_t {
    const auto& data = static_cast<Context*>(raw)->png;
    if (offset >= data.size()) return 0;
    len = std::min(len, data.size() - offset);
    memcpy(dest, data.data() + offset, len);
    return len;
  };
  uint32_t w, h;
  assert(xp_png_dimensions(&context, read, context.png.size(), &w, &h));
  const float scale = std::min({528.f / w, 792.f / h, 1.f});
  const int width = w * scale, height = h * scale;
  ViewerImage image(0, 0, width, height, false);
  context.out = &image;
  XpPngServices io{};
  io.context = &context;
  io.size = context.png.size();
  io.read = read;
  io.write = [](void* raw, uint32_t op, const uint8_t* bytes, size_t len) {
    return static_cast<Context*>(raw)->out->write(op, bytes, len);
  };
  io.target = [](void*, XpImageTarget*) {};
  io.progress = [](void*) {};
  const XpImageConfig config{0, 0, width, height, 528, 792, 0, 0, 1, 1, 0, 0};
  XpPageTarget target{};
  renderer.pageTarget(target, false);
  return xp_png_render(&io, &config, true) && image.paint(target.glyphs);
}

void imageCase() {
  ViewerImage image(12, 12, 16, 16, warm);
  const uint8_t dimension[] = {16, 0};
  assert(image.write(0, nullptr, 0));
  for (int i = 0; i < 2; ++i) assert(image.write(1, dimension, 2));
  Bytes pixels;
  for (int y = 0; y < 16; ++y) {
    pixels.insert(pixels.end(), {0x1b, 0xe4, 0x1b, static_cast<uint8_t>(y)});
    assert(image.write(1, pixels.data() + y * 4, 4));
  }
  assert(image.write(2, nullptr, 0));
  assert(image.captureHints(7));
  assert(admitted.count({UI_10_FONT_ID, 0, 0x2026}) == (std::string_view(phase) == "Image"));
  check();
  XpPageTarget target{};
  renderer.pageTarget(target, false);
  assert(image.paint(target.glyphs));
  auto before = display.pixels;
  bool body = false, edge = false;
  for (size_t i = 0; i < before.size(); ++i) {
    if (before[i] == 255) continue;
    if (i % residentpanel::stride() >= residentpanel::stride() - 8)
      edge = true;
    else
      body = true;
  }
  assert(body && edge);
  rebind();
  sdGuard::forbidReads(true);
  display.pixels.fill(0);
  assert(image.paint(target.glyphs));
  assert(before == display.pixels);

  // Repack the same rows, splitting a monochrome byte between calls.
  assert(image.write(0, nullptr, 0));
  for (int i = 0; i < 2; ++i) assert(image.write(1, dimension, 2));
  assert(image.write(1, pixels.data(), 13));
  assert(!image.write(2, nullptr, 0));
  assert(!image.write(1, pixels.data(), pixels.size()));
  assert(image.write(1, pixels.data() + 13, pixels.size() - 13));
  assert(image.write(2, nullptr, 0));
  display.pixels.fill(0);
  assert(image.paint(target.glyphs));
  assert(before == display.pixels);
  sdGuard::forbidReads(false);
}
}  // namespace

int main(int argc, char** argv) {
  assert(argc == 3);
  const std::string_view owner = argv[1];
  if (owner == "ViewerPng") {
    renderer.begin();
    renderer.setOrientation(GfxRenderer::Portrait);
    return viewerPng(argv[2]) ? 0 : 1;
  }
  const bool image = owner == "Image" || owner == "ImageTall";
  const bool reader = owner == "DefinitionReader" || owner == "LookupReader";
  assert(image || owner == "Lookup" || owner == "Definition" || reader);
  assert(std::string_view(argv[2]) == "cold" || std::string_view(argv[2]) == "warm");
  warm = std::string_view(argv[2]) == "warm";
  setbuf(stdout, nullptr);
  renderer.begin();
  renderer.setOrientation(GfxRenderer::Portrait);
  renderer.setClipRect(0, 0, 528, 792);
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  static EpdFont body(&notosans_14_regular);
  renderer.insertFont(14, EpdFontFamily(&body));
  for (int id : {8, 10, 12, UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID})
    renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  halClock.reset();
  phase = argv[1];
  if (owner == "Image") sdGuard::shortFace();
  sdGuard::begin(renderer, phase, 528);
  xp_test_screen_glyphs(trace);
  static auto fonts = renderer.getFontMap().raw();
  rebind();
  guard_init(&fonts, reader ? 14 : SMALL_FONT_ID, UI_10_FONT_ID);
  if (image)
    imageCase();
  else
    dictionaryCase(owner == "Definition" || owner == "DefinitionReader");
  xp_test_screen_glyphs(nullptr);
  assert(painted.empty());
  printf("missing requests=%zu\n", errors);
  return errors ? 1 : 0;
}
