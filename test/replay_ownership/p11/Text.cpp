#include <xp_simple_screen.h>
#include <xp_ui_text_settings.h>

#include <cstring>
#include <vector>

static bool rejectInstall, digestMismatch;
#include "fixture.inc"

static GfxRenderer renderer;
static int layouts, captions, passes, publications, deny;
static void* slot;
static struct {
  uint8_t lineSpacing;
  char sdFontFamilyName[2] = "x";
} SETTINGS;
static const XpParaAllocator* paragraphPhysicalAllocator() { return nullptr; }
struct Hyphenator {
  static int preferredLanguageId() { return 3; }
};
struct MappedInputManager {
  int mapLabels(const char*, const char*, const char*, const char*) { return 0; }
} mappedInputManager;
struct UITheme {
  static UITheme getInstance() { return {}; }
  struct Rect {
    int x, y, width, height;
  };
  Rect getHeaderRect(GfxRenderer&, bool, bool) { return {}; }
};
#define tr(...) ""
#define LOG_INF(...)
constexpr int UI_10_FONT_ID = 5;
template <class T, class... Args>
static auto makeUniqueNoThrow(Args&&... args) {
  if (deny && !--deny) return std::unique_ptr<T>{};
  return std::make_unique<T>(std::forward<Args>(args)...);
}

namespace textsettings {
struct PreviewLayout {
  std::unique_ptr<uint8_t[]> arena;
  size_t size = 0;
  XpUiTextPreviewKey key{};
} page;
PreviewLayout& previewLayout(void*) { return page; }
struct Preview {
  XpUiTextPreviewKey key{};
  XpUiTextPreviewGeometry geometry{};
  explicit Preview(int font) { key.font_id = font; }
  void drawCaption(GfxRenderer&, const char* caption) const {
    CHECK(active && pinned);
    std::vector<uint32_t> work((xp_bidi_workspace_size() + 3) / 4);
    CHECK(xp_bidi_workspace_init(work.data(), work.size() * 4) == 1);
    uint8_t visual[32];
    size_t n;
    CHECK(xp_bidi_apply_visual(reinterpret_cast<const uint8_t*>(caption), strlen(caption), 1, work.data(),
                               work.size() * 4, visual, sizeof(visual), &n) == 1);
    CHECK(std::string(reinterpret_cast<const char*>(visual), n) == "12 תירבע");
    ++captions;
  }
};
#include "bands.inc"
namespace textsettings {

extern "C" uint8_t* layout(XpUiTextSample* sample, XpUiRect rect) {
  CHECK(sample->key->font_id == 37 && sample->label_font == 5 && sample->padding == 8 && sample->gap == 4);
  CHECK(rect.x == 10 && sample->sd && sample->language == 3);
  ++layouts;
  sample->geometry->text_visible = 1;
  if (deny && !--deny) {
    delete[] sample->arena;
    return nullptr;
  }
  *sample->size = 1;
  return sample->arena ? sample->arena : new uint8_t[1]{77};
}
extern "C" bool record(const XpUiTextPreviewKey* key, const XpUiTextPreviewGeometry*, const uint8_t* bytes, size_t n,
                       XpUiPlan*, XpUiRect, uint8_t orientation, void* ctx, bool (*caption)(void*)) {
  CHECK(active && key->font_id == 37 && n == 1 && *bytes == 77 && orientation == 1);
  ++passes;
  if (input.fault == Fault::ScanGeneration) ++fontTableGeneration;
  return !pinned || caption(ctx);
}
extern "C" void forget(void* p) {
  slot = p;
  if (renderer.current == p) renderer.current = nullptr;
}
extern "C" void publish_hits(void*) {
  CHECK(!renderer.current);
  for (int i = 0; i < 24; ++i) CHECK(static_cast<uint64_t*>(slot)[i] == 0x1234);
  ++publications;
}
extern "C" bool xp_native_simple_current(void* p) { return p == renderer.current; }
extern "C" void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* args, size_t length,
                                               const XpUiScene* view, const XpUiPaint* paint, void* storage) {
  CHECK(screen == XP_SIMPLE_TEXT_SETTINGS && sizeof(Frame) == length);
  pinned = false;
  width = 113;
  return present(*static_cast<const Frame*>(args), *view, *paint) ? storage : nullptr;
}

extern "C" void set_tab(void*, uint8_t);
extern "C" bool show(void*);
extern "C" void exercise(void* owner) {
  input.admission = XP_FONT_SCREEN_RELOADED;
  CHECK(show(owner) && renderer.current && publications == 1);
  const auto source = *renderer.current;
  int calls = 0;
  auto visit = [](void* p, PresentationRows&) { ++*static_cast<int*>(p); };
  CHECK(source.withPresentationRows(visit, &calls) && calls == 1);
  CHECK(passes == 4 && layouts == 2 && captions == 2 && publications == 1);
  DetachedRows out;
  CHECK(!source.replay(slot, visit, &calls, &out, false) && !source.replay(slot, nullptr, nullptr, nullptr, false));
  set_tab(owner, 1);
  CHECK(!source.withPresentationRows(visit, &calls));
  set_tab(owner, 2);
  auto& saved = *static_cast<ListBandPresentation::Receipt*>(slot);
  --saved.commands;
  CHECK(!source.captureDetachedRows(out) && !out);
  ++saved.commands;
  for (auto fault : {Fault::ScanGeneration, Fault::RetryGeneration, Fault::Pin, Fault::Scratch, Fault::RetryPlan}) {
    input.fault = fault;
    CHECK(!source.withPresentationRows(visit, &calls));
  }
  input.fault = Fault::None;
  digestMismatch = true;
  CHECK(!source.captureDetachedRows(out) && !out);
  digestMismatch = false;
  for (int i = 1; i <= 3; ++i) {
    deny = i;
    CHECK(!source.captureDetachedRows(out) && !out && !deny);
  }
  CHECK(calls == 1 && publications == 1 && source.captureDetachedRows(out, true));
  rejectInstall = true;
  CHECK(!show(owner) && !renderer.current && publications == 1);
  CHECK(!source.withPresentationRows(visit, &calls) && calls == 1);
  rejectInstall = false;
  CHECK(show(owner) && publications == 2);
  page.arena.reset();
  CHECK(out.band(0, 1)[0] == 42);
}
}  // namespace textsettings

extern "C" void check(const XpUiCommand*);
int main() {
  const XpUiCommand commands[]{
      {.kind = XP_UI_CLEAR},
      {.rect = {10, 20, 300, 80}, .resource = XP_UI_TEXT_PREVIEW, .generation = 3, .kind = XP_UI_PAGE},
      {.rect = {10, 110, 50, 20}, .resource = 1, .generation = 3, .kind = XP_UI_TEXT_HANDLE},
  };
  check(commands);
  CHECK(!renderer.current && trace.str().find("text עברית 12") != std::string::npos);
}
