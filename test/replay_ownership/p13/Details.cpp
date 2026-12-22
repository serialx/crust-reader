#include <xp_simple_screen.h>

#include <optional>
#include <span>
#include <vector>

#include "DetailsSurface.h"
#include "fixture.inc"

static int visits, removed, drops, decodes, placeholders;
extern "C" void note(const char* name, int) {
  if (!strcmp(name, "drop-pixels")) ++drops;
}
struct {
  bool exists(const char* path) { return !strcmp(path, "/public.png"); }
  void remove(const char* path) {
    assert(exists(path));
    ++removed;
  }
} Storage;
struct SimpleBands {
  ListBandPresentation frame;
  const char* name{};
  SimpleBands(GfxRenderer& r, const XpUiScene& s, XpUiPaint) : frame(r, s) {}
};
struct RustActivityAdapter {
  static bool replayFrame(GfxRenderer&, const XpUiBuffer&, const ListBandPresentation::Receipt&, const XpUiPaint&,
                          ListBandPresentation::Freeze, PresentationSource::Use, void*, DetachedRows*);
};
struct Page {
  std::span<const uint8_t> sourceBytes() { return {reinterpret_cast<const uint8_t*>("body"), 4}; }
  uint32_t visibleTextOffset = 0;
};
using HtmlPages = std::vector<Page*>;
struct PageFonts {
  const XpLoadedFonts* owner{};
};
bool xp_details_paint(const uint8_t*, size_t, XpUiRect, int32_t, const XpLoadedFonts**) { return true; }
struct DetailsCover {
  bool prepare(GfxRenderer&, const std::string& path, XpUiRect) {
    assert(path == "/public.png");
    ++decodes;
    return scenario != "decode";
  }
  bool record(void*) { return true; }
};
struct Rect {
  int x, y, w, h;
};
struct {
  void drawCoverPlaceholder(GfxRenderer&, Rect) { ++placeholders; }
} GUI;
enum { STR_BACK, STR_DETAILS };
const char* tr(int) { return ""; }
struct Hints {
  const char *btn1, *btn2, *btn3, *btn4;
};
struct {
  Hints mapLabels(const char* a, const char* b, const char* c, const char* d) { return {a, b, c, d}; }
} mappedInputManager;
#include "details.inc"
void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value, size_t length, const XpUiScene* scene,
                                    const XpUiPaint*, void* operands) {
#include "prepare.inc"
  abort();
}
extern "C" void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* ops) {
  out->adopt(owner, *ops);
}
extern "C" SimpleBands* record(void*, const XpUiScene*, const DetailsFrame*);
static void visit(void*, PresentationRows&) { ++visits; }

int main() {
  XpUiCommand commands[2]{};
  commands[0].kind = XP_UI_CLEAR;
  commands[1].kind = XP_UI_TEXT_HANDLE;
  commands[1].generation = 1;
  XpUiScene scene{commands, nullptr, nullptr, 1, 2};
  const char* labels[12]{"", "Header"};
  DetailsFrame args{labels};
  auto page = std::make_unique<Surface>();
  const auto publish = [&] {
    xp_native_details_forget(page.get());
    std::unique_ptr<SimpleBands> frame(record(page.get(), &scene, &args));
    if (!frame) return false;
    renderer.publishPresentation(&page->detailReceipt->source);
    return true;
  };
  commands[1].resource = 1;
  assert(publish());
  auto source = *renderer.current;
  assert(!source.replay(nullptr, visit, nullptr, nullptr, false));
  assert(!source.replay(page.get(), visit, nullptr, &output, false));
  assert(!source.replay(page.get(), nullptr, nullptr, nullptr, false));
  assert(source.withPresentationRows(visit, nullptr) && visits == 1);
  assert(source.captureDetachedRows(output) && !output.canReleasePixels());
  output.reset();
  page->detailReceipt->commands = 24;
  assert(!source.captureDetachedRows(output));
  for (auto failure : {"collect", "install"}) {
    scenario = failure;
    assert(!publish() && !renderer.current && !source.captureDetachedRows(output));
    xp_native_details_forget(page.get());
    assert(!source.withPresentationRows(visit, nullptr));
  }
  scenario.clear();
  labels[0] = nullptr;
  assert(publish() && !source.withPresentationRows(visit, nullptr));
  assert(!source.captureDetachedRows(output, true));
  commands[1].resource = Cover;
  assert(publish() && source.withPresentationRows(visit, nullptr) && placeholders == 1);
  assert(source.captureDetachedRows(output, true) && output.canReleasePixels());
  output.reset();
  Page html;
  page->pages.push_back(&html);
  commands[1].resource = Html;
  assert(publish() && source.captureDetachedRows(output) && output.canReleasePixels());
  page->pages.clear();
  assert(output.releasePixels() && output.prepare());
  output.reset();
  assert(!source.captureDetachedRows(output));
  commands[1].resource = Cover;
  page->temporary = true;
  page->cover = "/public.png";
  assert(publish());
  assert(source.withPresentationRows(visit, nullptr) && decodes == 1);
  assert(source.captureDetachedRows(output) && !page->coverLoan && output.planBytes() == 192);
  output.reset();
  for (auto failure : {"decode", "digest"}) {
    scenario = failure;
    assert(!source.captureDetachedRows(output, true) && !output && !page->coverLoan);
  }
  scenario.clear();
  attempts = 0;
  assert(source.captureDetachedRows(output, true));
  const int allocations = attempts;
  output.reset();
  assert(!page->coverLoan && !removed);
  for (deny = 1; deny <= allocations; ++deny) {
    attempts = 0;
    assert(!source.captureDetachedRows(output, true) && !output && !page->coverLoan);
  }
  deny = 0;
  assert(source.captureDetachedRows(output, true));
  assert(!source.captureDetachedRows(parent, true) && !parent);
  assert(!output.planBytes() && !output.redrawScratch() && !output.allBandsPrepared());
  assert(*output.band(7, 1) == 73 && output.releasePixels());
  xp_native_details_forget(page.get());
  xp_native_details_drop(page.release());
  assert(takeDetailsCover() && !removed);
  commands[1] = {};
  assert(output.prepare() && *output.band(7, 1) == 73 && output.releasePixels());
  scenario = "decode";
  assert(!output.prepare() && !output && removed == 1);
  output.reset();
  assert(removed == 1 && drops > 0);
}
