#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIIcon.h>
#include <Memory.h>
#include <PreparedGfxTarget.h>
#include <Utf8.h>
#include <builtinFonts/all.h>
#include <components/overlays/option-dialog.h>
#include <fontIds.h>
#include <xp_app_header.h>
#include <xp_button_hints.h>
#include <xp_hal.h>
#include <xp_page_paint.h>
#include <xp_simple_screen.h>
#include <xp_ui_boot.h>
#include <xp_ui_dictionary.h>
#include <xp_ui_home.h>
#include <xp_ui_network.h>

#include <algorithm>
#include <cassert>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <fstream>
#include <map>
#include <sstream>
#include <string>
#include <string_view>
#include <tuple>

#include "../panel_reference/BandPaint.h"
#include "../reader_lifecycle/legacy_reader_chrome_wire.h"
#include "../ui_runtime/app_leaves.h"
#include "../ui_settings/View.h"
#include "ScreenHeap.h"
#include "SdGlyphGuard.h"
#include "Trace.h"
#include "components/HeaderBackTapTarget.h"
// The callbacks of a scene record through a native frame. The Rust recorder lends it its plan.
#define private public
#include "components/ListBandPresentation.h"
#undef private
#include "components/PreparedHeader.h"
#include "components/UIScale.h"
#include "components/icons/headerIcons.h"
#include "components/icons/search32.h"
#include "components/themes/lyra/Lyra3CoversTheme.h"
#include "components/themes/roundedraff/RoundedRaffTheme.h"
#include "images/Logo120.h"

namespace fui = freeink::ui;
#include "HeaderFixtureHardware.h"
#include "LegacyChrome.inc"
#include "clock_methods.inc"
#include "header_services.inc"
constexpr int cornerRadius = 6, hPaddingInSelection = 8, kBottomRadius = 15, kGuideFontId = SMALL_FONT_ID;
#include "theme_footers.inc"

// Captions and button labels are not drawn here. The panel captures compare them.
[[noreturn]] static void unusedLeaf() { std::abort(); }
static const struct {
  int homeThemeKind() const { return 0; }
  void drawHelpText(const GfxRenderer&, Rect, const char*) const { unusedLeaf(); }
  void drawSubHeader(const GfxRenderer&, Rect, const char*, const char*) const { unusedLeaf(); }
} headerTheme;
static const struct {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char*, const char*, const char*, const char*) const { unusedLeaf(); }
} mappedInputManager;
#define GUI headerTheme
#include "screen_header.inc"
// The leaves of the Rust frame use the global renderer.
static GfxRenderer* leafRenderer;
#define renderer (*leafRenderer)
#include "list_leaves.inc"
#undef renderer
#undef GUI

HalDisplay display;
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

// xp-ffi/src/test_support/list_frame.rs
struct RustUpdate {
  const XpPageTarget* page;
  const XpUiScene* scene;
  const XpUiRecorder* recorder;
  void (*draw)(void*, XpUiPlan*);
  void* context;
  int32_t font;
  bool pixels, forward;
  uint8_t* strip;
  uint8_t* shown[3];
};
struct RustFacts {
  uint32_t signature, generation;
  size_t bytes;
  bool partial;
};
extern "C" uint8_t xp_app_test_list_frame(const RustUpdate*, RustFacts*);
extern "C" uint32_t xp_ui_plan_signature(const XpUiPlan*, uint32_t seed);
extern "C" void xp_test_fail_allocation_after(size_t);
extern "C" size_t xp_test_allocation_attempts();

namespace {
struct Fixture {
  GfxRenderer renderer{display};
  std::map<uint32_t, std::string> labels;
  bool guard = false;
  bool valid = true;
  bool boot = false;
  const char* testTitle = nullptr;
  const char* trailing = nullptr;
  size_t freezes = 0;

  unsigned theme = 0;
  static bool header(uint32_t id) {
    return id == 0x80000001u || (id >= XP_UI_FILE_HEADER_FOLDER && id <= XP_UI_FILE_HEADER_PICKER) ||
           id == XP_UI_LIBRARY_HEADER;
  }
  static bool footer(uint32_t id) { return id == 0x80000002u || id == XP_UI_FILE_FOOTER || id == XP_UI_LIBRARY_FOOTER; }
  const char* title(uint32_t id) const {
    if (testTitle) return testTitle;
    if (id == 0x80000001u) return theme == 3 ? "Current book" : nullptr;
    return id == XP_UI_FILE_HEADER_PICKER ? "Select firmware file" : id == XP_UI_LIBRARY_HEADER ? "Library" : "Books";
  }
  void hints(bool legacy) {
    const auto paint = theme == 0   ? (legacy ? legacyDrawButtonHints : drawBaseHints)
                       : theme == 3 ? RoundedRaffThemeDrawButtonHints
                                    : LyraThemeDrawButtonHints;
    paint(renderer, "Back", "Select", "Up", "Down");
  }
  static void resetClock() { halClock.reset(); }
  const char* label(uint32_t id) const {
    auto i = labels.find(id);
    return i == labels.end() ? "An actual row with a wrapped title" : i->second.c_str();
  }
  static void resource(void* ctx, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
    auto& self = *static_cast<Fixture*>(ctx);
    auto& r = self.renderer;
    if (self.boot && c->resource == XP_UI_BOOT_LOGO) {
      r.drawImage(Logo120, c->rect.x, c->rect.y, c->rect.w, c->rect.h);
      return;
    }
    if (header(c->resource)) {
      resetClock();
      const auto b = c->rect;
      legacyDrawHeader(r, Rect{b.x, b.y, b.w, b.h}, self.title(c->resource), self.trailing, c->resource != 0x80000001u);
      return;
    }
    if (footer(c->resource)) {
      self.hints(true);
      return;
    }
    if (c->kind == XP_UI_TEXT_HANDLE || c->kind == XP_UI_HINT_TEXT) {
      r.drawUiText(*c, clip, self.label(c->resource));
      return;
    }
    // The fixture draws directly through the renderer, so apply the scene clip to partly visible rows.
    const auto previous = r.getClipRect();
    r.setClipRect(clip.x, clip.y, clip.w, clip.h);
    // Two inks exercise compositing over the selection and over previously drawn art.
    const auto rect = c->rect;
    r.fillRect(rect.x, rect.y, std::max<int>(1, rect.w), std::max<int>(1, rect.h), false);
    r.drawLine(rect.x, rect.y, rect.x + rect.w - 1, rect.y + rect.h - 1);
    r.setClipRect(previous[0], previous[1], previous[2], previous[3]);
  }
  static bool freeze(void* ctx, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& self = *static_cast<Fixture*>(ctx);
    ++self.freezes;
    if (self.boot && c.resource == XP_UI_BOOT_LOGO) {
      return frame.stamp(resource, ctx, c, clip);
    }
    if (header(c.resource))
      return frame.screenHeader(c, clip, self.title(c.resource), self.trailing, c.resource != 0x80000001u);
    if (footer(c.resource)) {
      return frame.stamp(
          [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) { static_cast<Fixture*>(p)->hints(false); },
          ctx, c, clip, [](void*) {});
    }
    if (c.kind == XP_UI_TEXT_HANDLE || c.kind == XP_UI_HINT_TEXT) return frame.text(c, clip, self.label(c.resource));
    return frame.stamp(resource, ctx, c, clip);
  }
  XpUiPaint bindings() {
    return {this, nullptr, nullptr,
            [](void* ctx, uint32_t, uint32_t g) -> uint8_t { return g == 1 && static_cast<Fixture*>(ctx)->valid; },
            resource};
  }
  void check(const XpUiScene& scene, const char* name, ListBandPresentation::Freeze capture = freeze) {
    sdGuard::begin(renderer, name, renderer.getScreenWidth());
    resetClock();
    if (std::string_view(name) == "Toolbar" || std::string_view(name) == "Reader menu" ||
        std::string_view(name) == "Menu percent")
      assert(xp_font_files_begin(renderer.getFontMap().raw()));
    ListBandPresentation frame(renderer, scene);
    if (std::string_view(name) == "Toolbar") frame.pageFontPixels(UI_12_FONT_ID, " ", 1);
    if (std::string_view(name) == "Reader menu") frame.pageFontPixels(UI_10_FONT_ID, " ", 1);
    if (std::string_view(name) == "Menu percent") frame.pageFontPixels(UI_10_FONT_ID, " ", 3);
    if (!frame.prepare(bindings(), capture)) {
      std::fprintf(stderr, "%s: scan or pinned plan refused\n", name);
      std::abort();
    }
    sdGuard::finish();
  }
  void compareInvertedList(const XpUiScene& scene) {
    const auto source = bindings();
    display.inverted = true;
    assert(renderer.drawUiScene(scene, &source));
    const auto logical = display.pixels;
    resetClock();
    display.pixels.fill(0x51);
    const auto untouched = display.pixels;
    {
      ListBandPresentation frame(renderer, scene);
      assert(frame.prepare(source, freeze, true) && frame.install());
      auto& resident = *display.source;
      for (unsigned repeat = 0; repeat < 2; ++repeat) {
        for (int first = 480; first >= 0; first -= resident.rows) {
          const int rows = std::min<int>(resident.rows, display.DISPLAY_HEIGHT - first);
          assert(resident.paint(resident.ctx, resident.scratch, first, rows) == XP_DISPLAY_OK);
          const size_t offset = first * display.DISPLAY_WIDTH_BYTES;
          for (int i = 0; i < rows * display.DISPLAY_WIDTH_BYTES; ++i) {
            assert(resident.scratch[i] == static_cast<uint8_t>(~logical[offset + i]));
          }
        }
        assert(display.pixels == untouched);
      }
    }
    ListBandPresentation stale(renderer, scene);
    assert(stale.prepare(source, freeze, true));
    display.inverted = false;
    assert(!stale.install() && !display.source);
  }
  void popup() {
    const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
    renderer.fillRect(w / 8, h / 3, w * 3 / 4, 60, false);
    renderer.drawRect(w / 8, h / 3, w * 3 / 4, 60);
    renderer.drawText(UI_12_FONT_ID, w / 8 + 12, h / 3 + 20, "Opening the book…");
  }
  // The Rust recorder and its popup layers against the native frame and a direct popup.
  void compareRust(const XpUiScene& scene, bool faults) {
    const auto source = bindings();
    resetClock();
    assert(renderer.drawUiScene(scene, &source));
    const auto list = display.pixels;
    popup();
    const auto layered = display.pixels;
    assert(list != layered);
    display.pixels.fill(0x3c);
    const auto untouched = display.pixels;
    resetClock();
    ListBandPresentation native(renderer, scene);
    assert(native.prepare(source, freeze));

    struct Lent {
      Fixture& fixture;
      ListBandPresentation frame;
      HeaderSample status{};
      bool sampled = false;
      // The header leaf gives the plan of the native header, checked by its signature below.
      static bool resource(void* raw, XpUiPlan* plan, const XpUiCommand* c, XpUiRect clip, const uint8_t* text,
                           size_t) {
        auto& self = *static_cast<Lent*>(raw);
        if (c->kind != XP_UI_TEXT && header(c->resource)) {
          const auto& fixture = self.fixture;
          const auto flag = [](bool set, uint8_t bit) { return static_cast<uint8_t>(set ? bit : 0); };
          const uint8_t flags =
              flag(c->resource != 0x80000001u, ListHeader::Back) | flag(!self.sampled, ListHeader::Sample);
          const ListHeader request{
              fixture.title(c->resource), fixture.trailing, nullptr, &self.status, c->rect, clip, flags};
          leafRenderer = &self.fixture.renderer;
          const auto before = leafRenderer->getClipRect();
          uintptr_t storage[8];
          xp_native_list_scope_begin(storage, plan, nullptr);
          assert(leafRenderer->currentPlan() == plan);
          const bool ready = xp_native_list_header(&request);
          xp_native_list_scope_end(storage);
          assert(!leafRenderer->currentPlan() && leafRenderer->getClipRect() == before);
          self.sampled |= ready;
          ++self.fixture.headerLeaves;
          return ready && xp_ui_plan_ready(plan);
        }
        self.frame.listPlan.reset(plan);
        bool ready;
        {
          GfxRenderer::RecordScope scope(self.fixture.renderer, *plan);
          ready = c->kind == XP_UI_TEXT ? self.frame.text(*c, clip, reinterpret_cast<const char*>(text))
                                        : freeze(&self.fixture, self.frame, *c, clip);
        }
        self.frame.listPlan.release();
        return ready;
      }
    };
    XpPageTarget page{};
    renderer.pageTarget(page);
    std::vector<uint8_t> strip(residentpanel::bandBytes());
    auto shown = std::make_unique<std::array<decltype(display.pixels), 3>>();
    // `denied` is one request of the fixture. Rust requests fail from `exhausted` on.
    const auto run = [&](bool pixels, size_t denied, size_t exhausted, RustFacts& facts) {
      resetClock();
      Lent lent{*this, {renderer, scene}};
      assert(lent.frame.collect(source, false));
      const XpUiRecorder recorder{&lent,
                                  [](void* raw, uint32_t, uint32_t generation) {
                                    return generation == 1 && static_cast<Lent*>(raw)->fixture.valid;
                                  },
                                  Lent::resource, nullptr};
      for (auto& picture : *shown) picture.fill(0x77);
      const RustUpdate update{&page,
                              &scene,
                              &recorder,
                              [](void* raw, XpUiPlan* plan) {
                                auto& self = *static_cast<Fixture*>(raw);
                                GfxRenderer::RecordScope scope(self.renderer, *plan);
                                self.popup();
                              },
                              this,
                              UI_12_FONT_ID,
                              pixels,
                              residentpanel::first() == 0,
                              strip.data(),
                              {(*shown)[0].data(), (*shown)[1].data(), (*shown)[2].data()}};
      screenHeap::beginSource(denied);
      xp_test_fail_allocation_after(exhausted);
      const auto result = xp_app_test_list_frame(&update, &facts);
      const auto blocks = xp_test_allocation_attempts();
      xp_test_fail_allocation_after(SIZE_MAX);
      return std::tuple{result, screenHeap::endSource(), blocks};
    };
    ++rustScenes;
    for (bool pixels : {false, true}) {
      RustFacts facts{};
      const auto [result, attempts, blocks] = run(pixels, SIZE_MAX, SIZE_MAX, facts);
      if (result) std::fprintf(stderr, "Rust frame: %u\n", result);
      assert(!result && !facts.partial && display.pixels == untouched);
      assert(facts.signature == xp_ui_plan_signature(native.listPlan.get(), 2166136261u));
      assert(facts.bytes == xp_ui_plan_bytes(native.listPlan.get()) && facts.generation == native.fontGeneration);
      assert((*shown)[0] == list && (*shown)[1] == layered && (*shown)[2] == layered);
      if (!faults) continue;
      assert(attempts >= 3 && blocks >= 6);
      for (size_t request = 0; request < attempts + blocks; ++request) {
        const bool rust = request >= attempts;
        const size_t denied = rust ? request - attempts : request;
        const auto [refused, reached, asked] = run(pixels, rust ? SIZE_MAX : denied, rust ? denied : SIZE_MAX, facts);
        screenHeap::requireReleased();
        // The memory error of any step.
        const bool memory = refused && refused % 10 == 1;
        if (!memory)
          std::fprintf(stderr, "%s request %zu of %zu: %u\n", rust ? "Rust" : "Native", denied,
                       rust ? blocks : attempts, refused);
        assert(memory && (rust ? asked : reached) > denied && display.pixels == untouched);
        ++(rust ? rustRefusals : nativeRefusals);
      }
    }
  }
  unsigned headerLeaves = 0;
  unsigned rustScenes = 0, rustRefusals = 0, nativeRefusals = 0;
  void compare(const XpUiScene& scene, bool faults) {
    const auto bindings = this->bindings();
    assert(renderer.drawUiScene(scene, &bindings));
    const auto oracle = display.pixels;
    resetClock();
    display.pixels.fill(0xba);
    const auto previous = display.pixels;
    size_t attempts;
    {
      screenHeap::beginSource(SIZE_MAX);
      auto owner = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
      assert(owner);
      auto& frame = *owner;
      assert(frame.prepare(bindings, freeze));
      const auto polls = gpio.samples;
      assert(frame.install() && display.source);
      attempts = screenHeap::endSource();
      assert(display.pixels == previous);
      const auto before = freezes;
      checkBandPaint(oracle, display.DISPLAY_HEIGHT, display.DISPLAY_WIDTH_BYTES, 0x93,
                     [&](uint8_t* dest, int first, int rows) {
                       screenHeap::beginBand();
                       assert(frame.paintRows(dest, first, rows));
                       screenHeap::endBand();
                     });
      assert(freezes == before && display.pixels == previous && gpio.samples == polls);
    }
    assert(!display.source);
    if (!faults) return;
    assert(attempts >= 2);
    for (size_t denied = 0; denied < attempts; ++denied) {
      const auto polls = gpio.samples;
      screenHeap::beginSource(denied);
      auto owner = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
      if (owner) {
        if (owner->prepare(bindings, freeze)) {
          // A refused item can leave a replayable prefix, starting with the scene clear.
          assert(owner->install());
          auto prefix = previous;
          assert(owner->paintRows(prefix.data(), 0, display.DISPLAY_HEIGHT));
          auto again = oracle;
          assert(owner->paintRows(again.data(), 0, display.DISPLAY_HEIGHT));
          assert(prefix == again);
        } else {
          assert(!owner->install());
        }
      }
      assert(screenHeap::endSource() > denied && gpio.samples - polls <= 1);
      owner.reset();
      screenHeap::requireReleased();
      assert(!display.source && display.pixels == previous);
      assert(renderer.drawUiScene(scene, &bindings) && display.pixels == oracle);
      display.pixels = previous;
      valid = false;
      assert(!renderer.drawUiScene(scene, &bindings) && display.pixels == previous);
      valid = true;
    }
    display.refuseInstall = true;
    {
      ListBandPresentation frame(renderer, scene);
      assert(frame.prepare(bindings, freeze));
      const auto polls = gpio.samples;
      assert(!frame.install() && gpio.samples == polls);
    }
    assert(!display.source && display.pixels == previous);
    display.refuseInstall = false;
    display.onInstall = [] { ++fontTableGeneration; };
    {
      ListBandPresentation frame(renderer, scene);
      assert(frame.prepare(bindings, freeze));
      const auto polls = gpio.samples;
      assert(!frame.install() && !display.source && gpio.samples == polls);
    }
    display.onInstall = nullptr;
    {
      ListBandPresentation frame(renderer, scene);
      assert(frame.prepare(bindings, freeze));
      ++fontTableGeneration;
      assert(!frame.install() && !display.source && display.pixels == previous);
    }
    valid = false;
    ListBandPresentation rejected(renderer, scene);
    assert(!rejected.prepare(bindings, freeze) && !renderer.drawUiScene(scene, &bindings));
    assert(!display.source && display.pixels == previous);
    valid = true;
    assert(renderer.drawUiScene(scene, &bindings) && display.pixels == oracle);
  }
};

void setHeaderTheme(const ThemeMetrics& metrics) {
  UITheme::metrics = &metrics;
  auto& tokens = fixtureHeaderTokens();
  tokens.headerSidePadding = metrics.headerSidePadding;
  tokens.headerUnderline = metrics.headerUnderlineSize;
  tokens.headerTitleAlign = static_cast<fui::TextAlign>(metrics.headerTitleAlign);
}

static GfxRenderer* headerRenderer;
extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  headerRenderer->pageTarget(*out, false);
  return headerRenderer->getFontCacheManager() != nullptr;
}
extern "C" void xp_app_test_header(const XpHeaderServices*, XpUiRect, XpAppText, XpAppText, bool, bool);
extern "C" void xp_app_test_wifi_subheader(const XpAppResources*, const XpUiWifiLayout*, XpUiRect, const char*);

void wifiSubheaders(Fixture& f, const ThemeMetrics& theme) {
  auto app = appTestResources();
  app.text_width = [](XpAppText t, int32_t font, uint8_t) -> int32_t {
    assert(t.data[t.len] == 0);
    return headerRenderer->getTextWidth(font, reinterpret_cast<const char*>(t.data));
  };
  app.text_draw = [](const XpUiCommand* c, XpUiRect, XpAppText t) {
    assert(t.data[t.len] == 0);
    headerRenderer->drawText(c->font, c->rect.x, c->rect.y, reinterpret_cast<const char*>(t.data));
  };
  XpUiWifiLayout layout{};
  layout.base.side_padding = theme.contentSidePadding;
  layout.base.fixed_font = UI_10_FONT_ID;
  layout.legacy_body_font = UI_12_FONT_ID;
  layout.theme = &theme == &LyraMetrics::values          ? 1
                 : &theme == &Lyra3CoversMetrics::values ? 2
                 : &theme == &RoundedRaffMetrics::values ? 3
                                                         : 0;
  const auto native = layout.theme == 1 || layout.theme == 2 ? LyraThemeDrawSubHeader : drawSubHeader;
  for (bool inverted : {false, true}) {
    display.inverted = inverted;
    for (const char* label : {"MAC: 00:11:22:33:44:55", "عنوان 00:11:22:33:44:55", ""}) {
      for (int width : {50, 173, 472}) {
        const Rect rect{3, 90, width, 34};
        display.pixels.fill(0x69);
        native(f.renderer, rect, label, "");
        const auto expected = display.pixels;
        display.pixels.fill(0x69);
        xp_app_test_wifi_subheader(&app, &layout, {3, 90, static_cast<int16_t>(width), 34}, label);
        assert(display.pixels == expected);
      }
    }
  }
}

void directHeaders(Fixture& f, const XpHeaderServices& services, const ThemeMetrics& theme) {
  auto& renderer = f.renderer;
  const auto width = static_cast<int16_t>(renderer.getScreenWidth());
  const auto height = static_cast<int16_t>(renderer.getScreenHeight());
  XpUiNetworkLayout layout{};
  layout.screen = layout.safe = {0, 0, width, height};
  layout.top_padding = theme.topPadding;
  layout.header_height = theme.headerHeight;
  XpUiUsbState state{};
  state.preparing = 1;
  XpUiNetworkTextServices texts{nullptr,
                                [](void*, uint32_t, int32_t, int16_t, uint8_t, uint8_t) -> int16_t { return 24; }};
  XpUiCommand commands[6]{};
  XpUiBuffer buffer{commands, nullptr, 6, 0};
  XpUiScene scene{};
  assert(xp_ui_network_usb_view(&state, &layout, &texts, &buffer, &scene));
  assert(scene.command_count >= 2 && commands[0].kind == XP_UI_CLEAR && commands[1].resource == XP_UI_NETWORK_HEADER);
  const auto usb = commands[1].rect;
  assert(usb.x == 0 && usb.y == theme.topPadding && usb.w == width && usb.h == theme.headerHeight);

  struct Case {
    XpUiRect rect;
    const char* caption;
    const char* count;
    bool list;
  };
  // Text Settings uses the list bounds even when its command has a different rectangle.
  const Case cases[] = {{usb, "USB Drive", nullptr, false},
                        {usb, "כונן USB", nullptr, false},
                        {{2, 3, 164, 42}, "Text Settings", nullptr, true},
                        {{0, 8, 201, 86}, "Rename a file with a long keyboard caption", nullptr, false},
                        {{0, 8, 201, 86}, "A long title beside a counter", "12/34", false}};
  for (const auto& [r, caption, count, list] : cases) {
    const Rect bounds = list ? UITheme::getInstance().getHeaderRect(renderer, true, false) : Rect{r.x, r.y, r.w, r.h};
    for (bool clipped : {false, true}) {
      renderer.setClipRect(clipped ? 17 : 0, 0, clipped ? 127 : width, clipped ? 56 : height);
      for (bool inverted : {false, true}) {
        display.inverted = inverted;
        for (bool touch : {true, false}) {
          gpio.touch = touch;
          halClock.reset();
          display.pixels.fill(0x69);
          legacyDrawHeader(renderer, bounds, caption, count, true);
          const auto expected = display.pixels;
          const int x = HeaderBackTapTarget::x, y = HeaderBackTapTarget::y;
          halClock.reset();
          display.pixels.fill(0x69);
          HeaderBackTapTarget::set(0, 0, 1, 1);
          xp_app_test_header(&services, r, {reinterpret_cast<const uint8_t*>(caption), strlen(caption)},
                             {reinterpret_cast<const uint8_t*>(count), count ? strlen(count) : 0}, true, list);
          assert(display.pixels == expected);
          assert(HeaderBackTapTarget::w == (touch ? 48 : 0));
          assert(HeaderBackTapTarget::containsUnpadded(x, y) == touch);
          assert(HeaderBackTapTarget::containsUnpadded(x + 47, y + 47) == touch);
          assert(!HeaderBackTapTarget::containsUnpadded(x + 48, y));
          assert(HeaderBackTapTarget::contains(x - 12, y) == touch);
          assert(!HeaderBackTapTarget::contains(x - 13, y));
        }
      }
    }
  }
  renderer.setClipRect(0, 0, width, height);
}

void bufferedHeaders(Fixture& f, bool wifi = false) {
  halClock.fixedMinute = -1;
  headerRenderer = &f.renderer;
  auto services = XP_HEADER_SERVICES;
  services.local = [](int64_t utc, uint8_t* hour, uint8_t* minute) {
    *hour = utc / 3600 % 24;
    *minute = utc / 60 % 60;
  };
  using Hide = CrossPointSettings::HIDE_BATTERY_PERCENTAGE;
  const char* titles[] = {nullptr,        "",         "7",
                          "אבגד English", "أبجد هوز", "A long title with enough words to truncate at the battery"};
  for (const auto* theme :
       {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values, &RoundedRaffMetrics::values}) {
    setHeaderTheme(*theme);
    directHeaders(f, services, *theme);
    if (wifi) wifiSubheaders(f, *theme);
    struct Case {
      const char* right;
      int16_t height;
      bool back, list;
    };
    constexpr Case cases[] = {{nullptr, 42, false, false}, {nullptr, 86, true, false},
                              {nullptr, 86, true, true},   {"17", 86, true, false},
                              {"", 86, true, false},       {"2.1.0-crust.3", 86, true, false},
                              {"2/3", 42, true, false}};
    for (const auto& [count, height, back, list] : cases) {
      if ((count != nullptr) != wifi) continue;
      const XpAppText trailing{reinterpret_cast<const uint8_t*>(count), count ? strlen(count) : 0};
      const XpUiRect bounds{3, 4, 231, height};
      const Rect expectedRect = list ? UITheme::getInstance().getHeaderRect(f.renderer, true, false)
                                     : Rect{bounds.x, bounds.y, bounds.w, bounds.h};
      for (const char* title : titles) {
        // Give Rust a bounded span with a visible sentinel beyond its end.
        std::string span = title ? title : "";
        span += '!';
        const XpAppText label{title ? reinterpret_cast<const uint8_t*>(span.data()) : nullptr, span.size() - 1};
        for (unsigned mask = 0; mask < 16; ++mask) {
          display.inverted = mask & 1;
          gpio.charging = mask & 2;
          powerManager.percent = (mask & 1) ? 1 : 100;
          gpio.touch = mask & 4;
          SETTINGS.clockShowInHeader = mask & 8;
          SETTINGS.clockFormat = mask & 1;
          SETTINGS.hideBatteryPercentage = (mask & 4) ? Hide::SHOW : Hide::HIDE_ALWAYS;
          const auto resetClock = [&] {
            halClock.reset();
            if (count) {
              const XpHalCalendar midnight{2026, 1, 2, 0, 0, 0};
              halClock.state = {xp_hal_clock_epoch(&midnight) - (mask & 2 ? 0 : 1), 1000, true, true};
            }
          };
          resetClock();
          display.pixels.fill(0x69);
          if (wifi) {
            const auto spec = uiScaleSpec();
            fui::GfxRendererFrame<1> ui(f.renderer, spec.smallFontId, spec.bodyFontId, spec.titleFontId);
            ui.target.setFont(fui::GfxRendererTarget::FONT_SMALL, SMALL_FONT_ID);
            ui.target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
            fui::HeaderProps props;
            const auto band = BaseTheme::prepareHeader(f.renderer, expectedRect, title, count, back, ui.target, props);
            fui::header(ui.frame, band, props);
          } else {
            legacyDrawHeader(f.renderer, expectedRect, title, nullptr, back);
          }
          const auto expected = display.pixels;
          const auto hit = std::array{HeaderBackTapTarget::x, HeaderBackTapTarget::y, HeaderBackTapTarget::w};
          resetClock();
          powerManager.samples = gpio.samples = 0;
          display.pixels.fill(0x69);
          HeaderBackTapTarget::set(0, 0, 1, 1);
          xp_app_test_header(&services, bounds, label, trailing, back, list);
          assert(powerManager.samples == 1 && gpio.samples == 1);
          assert(halClock.samples == unsigned(SETTINGS.clockShowInHeader));
          assert(HeaderBackTapTarget::w == hit[2]);
          assert(!hit[2] || (HeaderBackTapTarget::x == hit[0] && HeaderBackTapTarget::y == hit[1] &&
                             HeaderBackTapTarget::h == 48));
          if (display.pixels != expected) {
            const auto offset =
                std::mismatch(expected.begin(), expected.end(), display.pixels.begin()).first - expected.begin();
            fprintf(stderr, "header height %d mask %u title %s byte %td expected %u actual %u\n", height, mask,
                    title ? title : "(none)", offset, expected[offset], display.pixels[offset]);
            abort();
          }
        }
      }
    }
  }
  gpio.touch = display.inverted = false;
  powerManager.percent = 63;
  SETTINGS.hideBatteryPercentage = Hide::SHOW;
  SETTINGS.clockFormat = 0;
  halClock.reset();
}

void committedHeader(Fixture& f) {
  setHeaderTheme(BaseMetrics::values);
  XpUiCommand commands[2]{};
  commands[0].kind = XP_UI_CLEAR;
  commands[1].kind = XP_UI_BITMAP;
  commands[1].resource = XP_UI_LIBRARY_HEADER;
  commands[1].generation = 1;
  commands[1].rect = {0, 0, int16_t(f.renderer.getScreenWidth()), int16_t(UITheme::metrics->headerHeight)};
  const XpUiScene scene{commands, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0};
  // A short band forces the title and trailing text to share the strip with changing sensor labels.
  f.testTitle = "A long title across the clock and the battery reserve";
  f.trailing = "2/3";
  commands[1].rect.w = 340;
  commands[1].rect.h = 36;
  for (const auto* theme : {&BaseMetrics::values, &LyraMetrics::values, &RoundedRaffMetrics::values}) {
    auto metrics = *theme;
    setHeaderTheme(metrics);
    for (int side : {0, 1}) {
      metrics.headerBatterySide = side;
      for (unsigned level = 0; level <= 100; ++level) {
        powerManager.percent = level;
        for (bool charging : {false, true}) {
          gpio.charging = charging;
          SETTINGS.clockShowInHeader = true;
          SETTINGS.clockFormat = charging;
          halClock.valid = level != 1;
          f.compare(scene, level == 100 && charging && side == 0);
        }
      }
    }
  }
  setHeaderTheme(RoundedRaffMetrics::values);
  // Move the RTC across a minute boundary between the two uploads.
  SETTINGS.clockFormat = 0;
  halClock.valid = true;
  const auto bindings = f.bindings();
  auto upload = [&](int minute) {
    halClock.fixedMinute = minute;
    assert(f.renderer.drawUiScene(scene, &bindings));
    const auto expected = display.pixels;
    halClock.reset();
    powerManager.samples = gpio.samples = 0;
    ListBandPresentation frame(f.renderer, scene);
    assert(frame.prepare(bindings, Fixture::freeze) && frame.install());
    auto& source = *display.source;
    for (int pass = 0; pass < 2; ++pass) {
      halClock.fixedMinute = minute + pass;
      for (int first = residentpanel::first(); first >= 0; first -= source.rows) {
        const int rows = std::min<int>(source.rows, display.DISPLAY_HEIGHT - first);
        assert(source.paint(source.ctx, source.scratch, first, rows) == XP_DISPLAY_OK);
        assert(!memcmp(source.scratch, expected.data() + first * display.DISPLAY_WIDTH_BYTES,
                       rows * display.DISPLAY_WIDTH_BYTES));
      }
    }
    assert(halClock.samples == 1 && powerManager.samples == 1 && gpio.samples == 1);
    return expected;
  };
  const auto before = upload(599);
  assert(upload(600) != before);
  f.renderer.setClipRect(16, 0, 180, 36);
  for (const char* title : {"A", "A changing title too long for this narrow header"}) {
    f.testTitle = title;
    f.compare(scene, false);
  }
  f.renderer.setClipRect(0, 0, f.renderer.getScreenWidth(), f.renderer.getScreenHeight());
  for (unsigned minute = 0; minute < 24 * 60; ++minute) {
    halClock.fixedMinute = minute;
    for (bool twelve : {false, true}) {
      SETTINGS.clockFormat = twelve;
      f.compare(scene, false);
    }
  }
  halClock.fixedMinute = -1;
  f.testTitle = nullptr;
  f.trailing = nullptr;
  setHeaderTheme(BaseMetrics::values);
  halClock.valid = true;
  SETTINGS.clockFormat = 0;
  powerManager.percent = 63;
  SETTINGS.clockShowInHeader = true;
}

void splash(Fixture& f, bool guard = false) {
  f.boot = true;
  f.labels = {{XP_UI_BOOT_VERSION, "1.2.3"}, {XP_UI_BOOT_TITLE, "Crust Reader"}, {XP_UI_BOOT_SUBTITLE, "Booting…"}};
  XpUiCommand commands[5]{};
  XpUiBuffer buffer{commands, nullptr, 5, 0};
  XpUiBootLayout layout{};
  layout.view = XP_UI_BOOT_SPLASH;
  layout.refresh = XP_UI_FAST;
  layout.screen = {0, 0, int16_t(f.renderer.getScreenWidth()), int16_t(f.renderer.getScreenHeight())};
  layout.title_font = UI_10_FONT_ID;
  layout.small_font = SMALL_FONT_ID;
  layout.line_height = f.renderer.getLineHeight(UI_10_FONT_ID);
  const XpUiBootMetrics metrics{&f, [](void* p, uint32_t id, int32_t font, uint8_t style) -> int32_t {
                                  auto& owner = *static_cast<Fixture*>(p);
                                  return owner.renderer.getTextWidth(font, owner.label(id),
                                                                     EpdFontFamily::Style(style));
                                }};
  XpUiScene scene{};
  assert(xp_ui_boot_view(&layout, &metrics, &buffer, &scene));
  if (guard)
    f.check(scene, "Boot");
  else
    f.compare(scene, true);
  f.boot = false;
}

void home(Fixture& f, const char* file, int w) {
  std::ifstream source(file);
  std::string line;
  unsigned matched = 0;
  while (std::getline(source, line)) {
    std::istringstream header(line);
    std::string sceneName;
    unsigned count;
    int width, theme, books;
    assert(header >> sceneName >> width >> theme >> books >> count);
    assert(sceneName == "scene" && count <= XP_UI_MAX_COMMANDS);
    std::vector<XpUiCommand> commands(count);
    f.labels.clear();
    for (auto& c : commands) {
      assert(std::getline(source, line));
      auto cut = line.find('|');
      std::istringstream row(line.substr(0, cut));
      unsigned kind, paint, radius, stroke, style, align, lines, corners;
      assert(row >> kind >> c.rect.x >> c.rect.y >> c.rect.w >> c.rect.h >> c.resource >> c.generation >> c.font >>
             paint >> radius >> stroke >> style >> align >> lines >> corners);
      c.kind = kind;
      c.paint = paint;
      c.radius = radius;
      c.width = stroke;
      c.style = style;
      c.align = align;
      c.max_lines = lines;
      c.corners = corners;
      if (kind == XP_UI_TEXT_HANDLE || kind == XP_UI_HINT_TEXT) f.labels[c.resource] = line.substr(cut + 1);
    }
    if (w != width) continue;
    f.theme = theme;
    const ThemeMetrics* metrics[] = {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values,
                                     &RoundedRaffMetrics::values};
    setHeaderTheme(theme == 4 ? BaseMetrics::values : *metrics[theme]);
    const XpUiScene scene{commands.data(), nullptr, nullptr, 1, static_cast<uint16_t>(count), 0, 0, XP_UI_FAST, 0};
    if (f.guard) {
      // home-view uses the point size as the font ID.
      for (auto& c : commands) {
        if (c.font == 8) c.font = SMALL_FONT_ID;
        if (c.font == 10) c.font = UI_10_FONT_ID;
        if (c.font == 12) c.font = UI_12_FONT_ID;
      }
      f.check(scene, theme == 4 ? "Cover Grid" : "Home");
    } else {
      f.compare(scene, !theme && !books);
      f.compareRust(scene, !theme && !books);
    }
    ++matched;
  }
  assert(matched == (f.guard ? 16 : 12));
}

void lists(Fixture& f) {
  f.theme = 0;
  setHeaderTheme(BaseMetrics::values);
  const auto w = static_cast<int16_t>(f.renderer.getScreenWidth()),
             h = static_cast<int16_t>(f.renderer.getScreenHeight());
  XpUiReaderTheme theme{};
  theme.screen = theme.safe = {0, 0, w, h};
  theme.body_font = theme.small_font = theme.title_font = theme.help_font = UI_10_FONT_ID;
  theme.row_min = 48;
  theme.row_gap = 6;
  theme.row_padding = 8;
  theme.header_height = 64;
  theme.spacing = 6;
  theme.scroll_width = 4;
  XpUiCommand commands[XP_UI_MAX_COMMANDS]{};
  const XpUiBuffer buffer{commands, nullptr, XP_UI_MAX_COMMANDS, 0};
  XpUiHomeListHits hits{};
  const XpUiHomeRows rows{nullptr,
                          [](void*, uint16_t, uint16_t) -> uint8_t { return 1; },
                          [](void*, uint16_t i, XpUiHomeRow* row) -> uint8_t {
                            *row = {uint32_t(i) + 1, 40, 0, 50, uint32_t(i % 3 ? 0 : 60), 24, 0};
                            return 1;
                          },
                          [](void*, uint32_t, int32_t, uint8_t) -> int32_t { return 72; },
                          [](void*, uint32_t, int32_t, uint8_t, uint8_t, int16_t) -> int32_t { return 18; },
                          [](void*, int32_t) -> int32_t { return 18; },
                          reinterpret_cast<const uint8_t*>("/Books"),
                          6,
                          [](void*, int32_t, uint16_t, uint8_t) -> uint8_t { return 1; }};
  f.labels.clear();
  for (unsigned picker : {0, 1})
    for (unsigned books : {0, 12}) {
      XpUiFileState file{};
      xp_ui_file_init(&file, picker);
      XpUiFileLayout layout{theme, 48, 10, 0};
      XpUiFileFacts facts{};
      facts.count = books;
      facts.root = !picker;
      XpUiFileFeedback feedback{};
      XpUiScene scene{};
      assert(xp_ui_file_view(&file, &facts, &layout, &rows, &buffer, &feedback, &hits, &scene) == XP_UI_HOME_VIEW_OK);
      if (f.guard) {
        f.check(scene, picker ? "File picker" : "Files");
        continue;
      }
      f.compare(scene, !books);
      f.compareRust(scene, !books);
      f.compareInvertedList(scene);
    }
  for (unsigned variant = 0; variant < 6; ++variant) {
    XpUiLibraryState state{};
    xp_ui_library_init(&state);
    state.active_tab = variant % 3;
    state.collapsed = variant == 2;
    state.queried = variant == 3 || variant == 5;
    state.degraded = variant == 4;
    XpUiLibraryFacts facts{};
    facts.count = facts.books = variant < 3 ? 12 : 0;
    XpUiLibraryLayout layout{};
    layout.theme = theme;
    layout.content = theme.safe;
    layout.hints_height = 48;
    layout.tabs = {theme.screen, theme.safe, theme.body_font, theme.small_font, 40, 6, 12, 1, 6, 0, 0, 4, 0, {}};
    XpUiLibraryFeedback feedback{};
    XpUiScene scene{};
    assert(xp_ui_library_view(&state, &facts, &layout, &rows, &buffer, &feedback, &hits, &scene) == XP_UI_HOME_VIEW_OK);
    if (f.guard) {
      f.check(scene, "Library");
      continue;
    }
    f.compare(scene, !facts.books);
    f.compareInvertedList(scene);
  }
}
// The root and one section page with the rows of ../ui_settings.
void settings(Fixture& f) {
  f.theme = 0;
  setHeaderTheme(BaseMetrics::values);
  const auto w = static_cast<int16_t>(f.renderer.getScreenWidth()),
             h = static_cast<int16_t>(f.renderer.getScreenHeight());
  XpUiSettingsLayout layout{};
  layout.list.screen = layout.list.area = layout.safe = {0, 0, w, h};
  layout.list.font = layout.fixed_font = UI_12_FONT_ID;
  layout.small_font = layout.help_font = UI_10_FONT_ID;
  layout.list.row_height = 48;
  layout.list.row_gap = 3;
  layout.list.padding = layout.spacing = 8;
  layout.list.scroll_width = 3;
  layout.header_height = 84;
  layout.hints_height = 40;
  const XpUiSettingsResources rows{
      &f,
      [](void* raw, uint16_t i, XpUiSettingsRow* row) -> uint8_t {
        auto& labels = static_cast<Fixture*>(raw)->labels;
        const uint32_t id = 1 + i * 4;
        *row = {labels[id].c_str(),
                i % 3 ? nullptr : labels[id + 1].c_str(),
                i % 2 ? labels[id + 2].c_str() : nullptr,
                0,
                uint8_t(i % 2 == 0),
                uint8_t(i % 4 == 0),
                uint8_t(i != 5),
                0};
        return 1;
      },
      [](void* raw, const char* text, int32_t font, uint8_t bold) -> int32_t {
        return static_cast<Fixture*>(raw)->renderer.getTextWidth(font, text, EpdFontFamily::Style(bold));
      },
      [](void* raw, const char*, int32_t font, uint8_t, uint8_t lines, int16_t) -> int32_t {
        return static_cast<Fixture*>(raw)->renderer.getLineHeight(font) * std::min<int>(lines, 2);
      },
      [](void* raw, int32_t font) -> int32_t { return static_cast<Fixture*>(raw)->renderer.getLineHeight(font); },
      12,
      0};
  for (uint8_t kind : {XP_UI_SETTINGS_ROOT, XP_UI_SETTINGS_SECTION}) {
    f.labels.clear();
    for (unsigned i = 0; i < 12; ++i) {
      f.labels[1 + i * 4] =
          i == 4 ? "Automatic refresh after a long setting name that wraps" : "Setting " + std::to_string(i);
      f.labels[2 + i * 4] = "Its explanation";
      f.labels[3 + i * 4] = "Value " + std::to_string(i);
    }
    layout.kind = kind;
    XpUiListState state{.selected = 1, .visible = 1, .active = -1, .follow = 1}, next{};
    XpUiCommand commands[128]{};
    const XpUiBuffer buffer{commands, nullptr, 128, 0};
    XpUiScene scene{};
    XpUiSettingsHits hits{};
    assert(fixture_list_view(&state, &layout, &rows, &buffer, &next, &scene, &hits) == 1);
    assert(scene.command_count > 12);
    f.compare(scene, false);
    f.compareRust(scene, true);
  }
}
void homeTitleCuts(Fixture& f) {
  setHeaderTheme(RoundedRaffMetrics::values);
  XpUiCommand commands[2]{};
  commands[0].kind = XP_UI_CLEAR;
  auto& header = commands[1];
  header.kind = XP_UI_BITMAP;
  header.resource = 0x80000001u;
  header.generation = 1;
  header.rect = {0, 0, 350, 60};
  const XpUiScene scene{commands, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0};
  XpUiCommand cut{};
  auto record = [&](bool reuse) {
    f.resetClock();
    assert(xp_font_files_begin(f.renderer.getFontMap().raw()));
    ListBandPresentation frame(f.renderer, scene);
    if (reuse) frame.homeTitle = &cut;
    assert(frame.prepare(f.bindings(), Fixture::freeze));
    if (reuse) cut.generation = fontTableGeneration.load();
    return xp_ui_plan_signature(frame.recordingList(), 1);
  };
  for (const char* title :
       {"01 가나다라마바사아자차카타파하가나다라마바사아자차카타파하",
        "02 officeofficeofficeofficeofficeofficeofficeoffice", "03 אבגדאבגדאבגדאבגדאבגדאבגדאבגדאבגדאבגדאבגדאבגד"}) {
    f.testTitle = title;
    cut = {};
    header.rect.w = 350;
    auto expected = record(false);
    assert(expected == record(true) && cut.text_len);
    sdGuard::forbidReads(true);
    assert(expected == record(true));
    sdGuard::forbidReads(false);
    for (int i = 0; i < 4; ++i) {
      cut.text_len = 1;
      if (i == 0) ++cut.generation;
      if (i == 1) ++cut.font;
      if (i == 2) cut.style ^= 1;
      if (i == 3) header.rect.w -= 60;
      expected = record(false);
      assert(expected == record(true));
    }
  }
  f.testTitle = nullptr;
}

extern "C" bool xp_app_test_fit_title(const void*, const XpUiCommand*, const char*, const char*);
void titleWidths(GfxRenderer& renderer) {
  const auto* fonts = renderer.getFontMap().raw();
  for (const char* title :
       {"01 가나다라마바사아자차카타파하가나다라마바사아자차카타파하", "02 officeofficeofficeofficeoffice",
        "03 ÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁ", "04 אבגדאבגדאבגדאבגדאבגדאבגדאבגד"}) {
    for (int width : {96, 132, 177}) {
      std::string fitted;
      for (bool rust : {false, true}) {
        sdGuard::begin(renderer, "Reader title", width);
        assert(xp_font_files_begin(fonts));
        auto* plan = xp_ui_plan_create(residentpanel::width(), residentpanel::height(), 24 * 1024);
        assert(plan);
        {
          GfxRenderer::RecordScope record(renderer, *plan);
          if (rust) {
            XpUiCommand command{};
            command.font = UI_12_FONT_ID;
            command.rect.w = width;
            assert(xp_app_test_fit_title(fonts, &command, title, fitted.c_str()));
          } else {
            auto line = UiPlanMetrics::fitTitle(renderer, UI_12_FONT_ID, title, width, 0);
            assert(line);
            fitted = line.get();
          }
          renderer.drawText(UI_12_FONT_ID, 0, 25, fitted.c_str());
        }
        assert(xp_font_screen_load_pixels(fonts, XP_PIXELS_ONLY, plan) == XP_FONT_SCREEN_BOUND);
        xp_ui_plan_drop(plan);
        assert(fitted.size() >= 3);
        sdGuard::checkTitleEdge(fitted == title ? "" : title + (fitted.size() - 3));
        sdGuard::finish();
      }
      assert(xp_font_files_begin(fonts));
      assert(fitted == renderer.truncatedText(UI_12_FONT_ID, title, width));
      xp_font_files_cancel(fonts);
    }
  }
}

void rowCuts(GfxRenderer& renderer) {
  const auto* fonts = renderer.getFontMap().raw();
  for (const char* title :
       {"01 가나다라마바사아자차카타파하가나다라마바사아자차카타파하", "02 officeofficeofficeofficeoffice",
        "03 ÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁÁ", "04 אבגדאבגדאבגדאבגדאבגדאבגדאבגד"}) {
    XpUiCommand commands[2]{};
    commands[0].kind = XP_UI_CLEAR;
    auto& label = commands[1];
    label.kind = XP_UI_TEXT_HANDLE;
    label.resource = label.generation = 1;
    label.rect = {8, 10, 132, 58};
    label.max_lines = 2;
    label.font = UI_10_FONT_ID;
    const XpUiRect clip{0, 0, 528, 792};
    uint32_t expected = 0;
    for (int pass = 0; pass < 3; ++pass) {
      if (pass < 2) sdGuard::begin(renderer, "Library cuts", 132);
      RowCuts cuts;
      if (pass == 2) {
        cuts.read(commands, 2);
        assert(cuts.height(1, label.font, 0, 132) == 48);
        sdGuard::forbidReads(true);
      }
      assert(xp_font_files_begin(fonts));
      assert(xp_font_screen_page_pixels(fonts, UI_12_FONT_ID, "H", 1));
      if (pass == 1) assert(RowCuts::measure(renderer, &cuts, 1, title, label.font, 0, 2, 132) == 48);
      auto* plan = xp_ui_plan_create(residentpanel::width(), residentpanel::height(), 24 * 1024);
      assert(plan);
      {
        GfxRenderer::RecordScope record(renderer, *plan);
        if (pass == 0) {
          renderer.drawUiText(label, clip, title);
        } else {
          assert(cuts.paint(renderer, label, clip, title));
        }
      }
      assert(xp_font_screen_load_pixels(fonts, true, plan) == XP_FONT_SCREEN_BOUND);
      const auto signature = xp_ui_plan_signature(plan, 1);
      if (!pass) expected = signature;
      assert(expected == signature);
      xp_ui_plan_drop(plan);
      if (pass == 1) cuts.save(commands, 2);
      if (pass < 2) sdGuard::finish();
      sdGuard::forbidReads(false);
    }
    for (int mismatch = 0; mismatch < 5; ++mismatch) {
      RowCuts cuts;
      cuts.read(commands, 2);
      if (mismatch == 0) cuts.forget(1);
      if (mismatch == 4) ++fontTableGeneration;
      assert(!cuts.height(1, mismatch == 1 ? UI_12_FONT_ID : label.font, mismatch == 2, mismatch == 3 ? 133 : 132));
    }
  }
}

void chapterCuts(Fixture& f) {
  XpUiCommand commands[2]{};
  commands[0].kind = XP_UI_CLEAR;
  auto& label = commands[1];
  label.kind = XP_UI_TEXT_HANDLE;
  label.generation = 1;
  label.font = UI_10_FONT_ID;
  label.max_lines = 1;
  const XpUiScene scene{commands, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0};
  auto record = [&](XpChapterCuts* cuts) {
    assert(xp_font_files_begin(f.renderer.getFontMap().raw()));
    ListBandPresentation frame(f.renderer, scene);
    frame.chapterCuts = cuts;
    assert(frame.prepare(f.bindings(), Fixture::freeze));
    return xp_ui_plan_signature(frame.recordingList(), 1);
  };
  for (uint8_t stride : {1, 4}) {
    label.resource = 1 + 2 * stride;
    for (const char* title :
         {"가나다라마바사아자차카타파하가나다라마바사아자차카타파하", "office office office office office",
          "áéíóú áéíóú áéíóú", "אבגדאבגדאבגדאבגדאבגדאבגדאבגדאבגד"}) {
      f.labels[label.resource] = title;
      label.rect = {0, 0, 120, 48};
      XpChapterCuts cuts{};
      cuts.first = 1;
      cuts.stride = stride;
      auto expected = record(nullptr);
      assert(record(&cuts) == expected && cuts.lengths[2]);
      sdGuard::forbidReads(true);
      assert(record(&cuts) == expected);
      sdGuard::forbidReads(false);
      for (int mismatch = 0; mismatch < 4; ++mismatch) {
        cuts.lengths[2] = 1;
        if (mismatch == 0) ++cuts.generation;
        if (mismatch == 1) ++cuts.font;
        if (mismatch == 2) cuts.style ^= 1;
        if (mismatch == 3) label.rect.w -= 20;
        expected = record(nullptr);
        assert(record(&cuts) == expected);
      }
    }
  }
}

void fullBatch(Fixture& f) {
  // The clipped dense fixture now fits below the cap. Exercise it with 512 visible keys.
  XpUiCommand commands[33]{};
  commands[0].kind = XP_UI_CLEAR;
  for (int row = 0; row < 32; ++row) {
    auto& c = commands[row + 1];
    c.kind = XP_UI_TEXT_HANDLE;
    c.rect = {8, int16_t(24 * row), 492, 24};
    c.font = UI_10_FONT_ID;
    c.generation = 1;
    c.resource = row + 1;
    c.max_lines = 1;
    auto& text = f.labels[c.resource];
    text.clear();
    for (int i = 0; i < 16; ++i) utf8AppendCodepoint(0xac00 + row * 16 + i, text);
  }
  f.check({commands, nullptr, nullptr, 1, 33, 0, 0, XP_UI_FAST, 0}, "Full batch");
}

void dense(Fixture& f) {
  // Same 72-syllable names as ui_screens/pretendard.py.
  XpUiCommand commands[13]{};
  commands[0].kind = XP_UI_CLEAR;
  for (int row = 0; row < 12; ++row) {
    auto& c = commands[row + 1];
    c.kind = XP_UI_TEXT_HANDLE;
    c.rect = {8, int16_t(48 * row), 492, 44};
    c.font = UI_10_FONT_ID;
    c.generation = 1;
    c.resource = row + 1;
    c.max_lines = 1;
    auto& label = f.labels[c.resource];
    label = std::to_string(100 + row).substr(1) + " ";
    for (int i = 0; i < 72; ++i) utf8AppendCodepoint(0xac00 + ((row * 80 + i) * 71) % 11172, label);
    label += ".epub";
  }
  f.check({commands, nullptr, nullptr, 1, 13, 0, 0, XP_UI_FAST, 0}, "dense 12x72");
  f.check({commands, nullptr, nullptr, 1, 13, 0, 0, XP_UI_FAST, 0}, "Files dense");
  // Plan truncation must not silently remove the last rows from the test.
  for (int row = 0; row < 12; ++row) sdGuard::expectPaint(0xac00 + (row * 80 * 71) % 11172);
  const auto* owner = f.renderer.getFontMap().raw();
  for (int count : {0, 92}) {
    sdGuard::begin(f.renderer, "card removed", 792);
    assert(xp_font_files_begin(owner));
    sdGuard::failAfterReads(count);
    const XpUiScene scene{commands, nullptr, nullptr, 1, 13, 0, 0, XP_UI_FAST, 0};
    ListBandPresentation frame(f.renderer, scene);
    assert(frame.prepare(f.bindings(), Fixture::freeze));
    assert(xp_font_files_begin(owner));
    xp_font_files_cancel(owner);
    sdGuard::failAfterReads(-1);
  }
  // Pretendard's space advances the pen but has no ink in the visible plan.
  sdGuard::blankSpace(true);
  f.labels[1] = "01 short name.epub";
  const XpUiScene shortList{commands, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0};
  f.check(shortList, "Files");
  sdGuard::forbidReads(true);
  assert(xp_font_files_begin(owner));
  ListBandPresentation warm(f.renderer, shortList);
  assert(warm.prepare(f.bindings(), Fixture::freeze));
  sdGuard::forbidReads(false);
  sdGuard::blankSpace(false);
}

void cuts(GfxRenderer& renderer) {
  const auto* owner = renderer.getFontMap().raw();
  unsigned seed = 12345;
  const char* parts[] = {"office fi ", "אבגד (12) ", "안녕 ", "1234567890 ", "Á ", "🦄 ", "‘File’ "};
  for (int w = 0; w <= 792; ++w) {
    std::string label = "fi 안녕 אבגד ";
    for (int i = 0; i < 32; ++i) {
      seed = seed * 1664525u + 1013904223u;
      label += parts[(seed >> 16) % std::size(parts)];
    }
    for (bool preload : {false, true}) {
      sdGuard::begin(renderer, preload ? "warm cut" : "cold cut", w);
      const auto style = w % 2 ? EpdFontFamily::BOLD : EpdFontFamily::REGULAR;
      // Load the optional substitution table before the UI scan.
      auto warm = label + "M�‘…";
      if (preload)
        assert(xp_sd_font_prewarm(
                   owner, UI_10_FONT_ID, [](const void* p, uint32_t) { return static_cast<const char*>(p); },
                   warm.c_str(), 1, 1 << style, 0, 1, 0) >= 0);
      auto draw = [&] {
        const auto line = renderer.truncatedText(UI_10_FONT_ID, label.c_str(), w, style);
        renderer.drawText(UI_10_FONT_ID, 0, 0, line.c_str(), true, style);
        renderer.drawText(UI_12_FONT_ID, 0, 50, "M");
      };
      assert(xp_font_files_begin(owner));
      auto* plan = xp_ui_plan_create(residentpanel::width(), residentpanel::height(), 24 * 1024);
      assert(plan);
      {
        GfxRenderer::RecordScope record(renderer, *plan);
        draw();
      }
      assert(xp_font_screen_load_pixels(owner, XP_PIXELS_ONLY, plan) == XP_FONT_SCREEN_BOUND);
      XpPageTarget page{};
      renderer.pageTarget(page, false);
      sdGuard::forbidReads(true);
      assert(xp_font_screen_pin_resident(owner));
      assert(xp_ui_plan_replay(plan, &page.glyphs));
      assert(xp_font_screen_end(owner));
      sdGuard::forbidReads(false);
      xp_ui_plan_drop(plan);
      sdGuard::finish();
    }
  }
}

void overlays(Fixture& f) {
  XpUiReaderTheme theme{};
  theme.safe = theme.screen = {0, 0, int16_t(f.renderer.getScreenWidth()), int16_t(f.renderer.getScreenHeight())};
  theme.body_font = UI_10_FONT_ID;
  theme.small_font = SMALL_FONT_ID;
  theme.title_font = UI_12_FONT_ID;
  theme.row_min = 48;
  theme.row_padding = theme.space_md = 8;
  theme.scroll_width = 3;
  theme.space_sm = 4;
  theme.space_lg = 16;
  theme.control_radius = theme.sheet_radius = 12;
  XpUiCommand commands[129]{};
  commands[0].kind = XP_UI_CLEAR;
  XpUiBuffer buffer{commands + 1, nullptr, 128, 0};
  XpUiScene scene{};
  const XpUiReaderRows rows{nullptr,
                            [](void*, uint16_t, uint16_t) -> uint8_t { return 1; },
                            [](void*, uint16_t i, XpUiReaderRow* row) -> uint8_t {
                              row->label = 100 + i;
                              return 1;
                            },
                            [](void*, uint32_t, int32_t, uint8_t) -> int32_t { return 120; },
                            [](void*, uint32_t, int32_t, uint8_t, uint8_t, int16_t) -> int32_t { return 24; },
                            [](void*, int32_t) -> int32_t { return 24; },
                            10,
                            16,
                            1};
  XpUiReaderToolbarModel model{};
  model.panel = model.dense_rows = 1;
  model.panel_title = 90;
  f.labels[90] = "Contents";
  for (unsigned i = 0; i < rows.count; ++i) f.labels[100 + i] = "Chapter 안녕 " + std::to_string(i);
  XpUiListState state{}, next{};
  XpUiReaderHitLayout layout{};
  assert(xp_ui_reader_toolbar_view(&state, &model, &theme, &rows, &buffer, &next, &scene, &layout) ==
         XP_UI_READER_VIEW_OK);
  scene.commands = commands;
  ++scene.command_count;
  f.check(scene, "Toolbar");

  XpUiReaderListState chapter{}, selected{};
  xp_ui_reader_list_init(&chapter, 1);
  theme.header_height = 64;
  f.labels[100] = "Office 안녕 אבגד " + std::string(90, 'A');
  assert(xp_ui_reader_list_view(&chapter, XP_UI_READER_CHAPTERS, &theme, &rows, &buffer, &selected, &scene, &layout) ==
         XP_UI_READER_VIEW_OK);
  f.check(scene, "Chapter picker");

  theme.fixed_title_font = UI_12_FONT_ID;
  theme.help_font = SMALL_FONT_ID;
  theme.tab_height = 36;
  for (auto kind : {XP_UI_READER_MENU, XP_UI_READER_BOOKMARKS, XP_UI_READER_CLIPPINGS, XP_UI_READER_END}) {
    xp_ui_reader_list_init(&chapter, 0);
    assert(xp_ui_reader_list_view(&chapter, kind, &theme, &rows, &buffer, &selected, &scene, &layout) ==
           XP_UI_READER_VIEW_OK);
    if (kind == XP_UI_READER_END) {
      scene.commands = commands;
      ++scene.command_count;
    }
    f.check(scene, kind == XP_UI_READER_MENU        ? "Reader menu"
                   : kind == XP_UI_READER_BOOKMARKS ? "Bookmarks"
                   : kind == XP_UI_READER_CLIPPINGS ? "Clippings"
                                                    : "End of book");
    if (kind == XP_UI_READER_MENU) {
      assert(scene.command_count < 128);
      auto& percent = commands[1 + scene.command_count++];
      percent = {};
      percent.kind = XP_UI_TEXT_HANDLE;
      percent.resource = 0x40000001;
      percent.font = UI_12_FONT_ID;
      percent.rect = {24, 96, 100, 40};
      percent.max_lines = percent.generation = 1;
      f.labels[percent.resource] = "75%";
      f.check(scene, "Menu percent");
    }
  }

  XpUiCommand section[3]{};
  section[0].kind = XP_UI_CLEAR;
  for (int i = 1; i <= 2; ++i) {
    auto& text = section[i];
    text.kind = XP_UI_TEXT_HANDLE;
    text.rect = {int16_t(12 + (i - 1) * 240), 96, 220, 48};
    text.font = UI_10_FONT_ID;
    text.max_lines = text.generation = 1;
    text.resource = i;
  }
  f.labels[1] = "Reading font 글꼴";
  f.labels[2] = "Office אבגד with a long family name";
  f.check({section, nullptr, nullptr, 1, 3, 0, 0, XP_UI_FAST, 0}, "Settings section");

  const XpUiMetrics metrics{nullptr,
                            [](void*, int32_t, const uint8_t*, uint16_t n, uint8_t) -> int32_t { return n * 12; },
                            [](void*, int32_t) -> int32_t { return 24; }};
  const XpUiDictionaryPopup popup{theme.screen, UI_12_FONT_ID, 12, 10, 2, 8, 0, 0.4f, 1, 0, {}};
  const char* message = "No match 안녕";
  assert(xp_ui_dictionary_popup(&popup, message, &metrics, &buffer, &scene));
  f.labels[commands[3].resource] = message;
  scene.commands = commands;
  ++scene.command_count;
  f.check(scene, "Lookup message");

  // XP_HOME_BAND_TEST excludes popup submission. Record its message painter
  // and the SDK control used by the UI font picker as individual resources.
  commands[1] = {};
  commands[1].kind = XP_UI_BITMAP;
  commands[1].generation = commands[1].resource = 1;
  commands[1].rect = theme.screen;
  scene.command_count = 2;
  f.check(scene, "Message popup", [](void* raw, ListBandPresentation&, const XpUiCommand&, XpUiRect) {
    auto& r = static_cast<Fixture*>(raw)->renderer;
    const char* message = "Opening 안녕…";
    BaseTheme::paintPopup(r, message, BaseTheme::popupBounds(r, message));
    return true;
  });
  f.check(scene, "Status picker", [](void* raw, ListBandPresentation& list, const XpUiCommand&, XpUiRect) {
    list.popupUnderlay = ListBandPresentation::PopupUnderlay::StatusDigits;
    list.includeHeaderMetrics();
    static_cast<Fixture*>(raw)->renderer.drawText(SMALL_FONT_ID, 8, 48, "Progress");
    return true;
  });
  f.check(scene, "Font picker", [](void* raw, ListBandPresentation& list, const XpUiCommand&, XpUiRect) {
    list.includeHeaderMetrics();
    auto& r = static_cast<Fixture*>(raw)->renderer;
    fui::GfxRendererTarget target(r);
    target.setFont(fui::GfxRendererTarget::FONT_BODY, UI_10_FONT_ID);
    const auto device = target.deviceContext();
    fui::InteractionBuffer<8> hits;
    fui::Frame<8> frame(target, device, {}, hits);
    const fui::DialogOption options[] = {
        {"Default"}, {"안녕 Regular", 1, 1, fui::StateFocused}, {"Office אבגד with a long family name that wraps"}};
    fui::OptionDialogProps props;
    props.title = "UI Font";
    props.titleText.font = props.buttonText.font = fui::GfxRendererTarget::FONT_BODY;
    props.titleText.bold = true;
    props.verticalOptions = true;
    props.options = options;
    props.optionCount = std::size(options);
    const int16_t width = r.getScreenWidth() * 3 / 4;
    fui::optionDialog(frame, {20, 20, width, fui::optionDialogHeight(target, props, width)}, props);
    return true;
  });
}

void guardScreens(Fixture& f, const char* path) {
  auto& r = f.renderer;
  for (auto orientation : {GfxRenderer::Portrait, GfxRenderer::LandscapeClockwise}) {
    r.setOrientation(orientation);
    r.setClipRect(0, 0, r.getScreenWidth(), r.getScreenHeight());
    if (orientation == GfxRenderer::Portrait) {
      fullBatch(f);
      dense(f);
      rowCuts(r);
      homeTitleCuts(f);
      chapterCuts(f);
      titleWidths(r);
    }
    setHeaderTheme(BaseMetrics::values);
    XpUiCommand header[2]{};
    header[0].kind = XP_UI_CLEAR;
    header[1].kind = XP_UI_BITMAP;
    header[1].resource = XP_UI_LIBRARY_HEADER;
    header[1].generation = 1;
    header[1].rect = {0, 0, int16_t(r.getScreenWidth()), 64};
    for (unsigned percent : {0, 9, 10, 99, 100}) {
      powerManager.percent = percent;
      gpio.charging = percent % 2;
      SETTINGS.clockFormat = gpio.charging;
      halClock.fixedMinute = gpio.charging ? 0 : 23 * 60 + 59;
      f.check({header, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0}, "Header");
      sdGuard::expectPaint(':');
      sdGuard::expectPaint('%');
    }
    for (const char* title : {"Wi-Fi Networks", "Display QR"}) {
      f.testTitle = title;
      f.trailing = title[0] == 'W' ? "1/14" : nullptr;
      f.check({header, nullptr, nullptr, 1, 2, 0, 0, XP_UI_FAST, 0}, "Header");
    }
    f.testTitle = f.trailing = nullptr;
    splash(f, true);
    home(f, path, r.getScreenWidth());
    lists(f);
    overlays(f);
  }
  cuts(r);
  sdGuard::summary();
  sdGuard::checkCoverage();
}

}  // namespace

extern "C" void xp_app_test_hints(const XpAppResources*, XpPageTarget*, const XpButtonHintFacts*, const XpAppText*,
                                  size_t, const XpUiRect*, XpUiPlan*);

static void compareHints(GfxRenderer& r) {
  static GfxRenderer* target = &r;
  auto app = appTestResources();
  app.text_width = [](XpAppText text, int32_t font, uint8_t) -> int32_t {
    char s[128]{};
    assert(text.len < sizeof(s));
    if (text.len) memcpy(s, text.data, text.len);
    return target->getTextWidth(font, s);
  };
  app.line_height = [](int32_t font) -> int32_t { return target->getLineHeight(font); };
  for (uint8_t theme : {0, 1, 2, 3}) {
    // Ubuntu 10 measures these pairs one pixel below and above each padded width.
    const char* labels[] = {
        "",    "Auswahl bestätigen und weiterlesen", theme ? "Go aam" : "Go mmmd", theme ? "Go bbm" : "Go wwwm", "Up",
        "Down"};
    const int limit = (theme ? 80 : 106) - 8;
    const int font = theme ? SMALL_FONT_ID : UI_10_FONT_ID;
    assert(r.getTextWidth(font, labels[2]) == limit - 1);
    assert(r.getTextWidth(font, labels[3]) == limit + 1);
    XpAppText input[6];
    for (size_t i = 0; i < 6; ++i) input[i] = {reinterpret_cast<const uint8_t*>(labels[i]), strlen(labels[i])};
    const auto native = theme == 0   ? drawBaseHints
                        : theme == 3 ? RoundedRaffThemeDrawButtonHints
                                     : LyraThemeDrawButtonHints;
    for (uint8_t o : {0, 1, 2, 3}) {
      const auto orientation = static_cast<GfxRenderer::Orientation>(o);
      r.setOrientation(orientation);
      r.setClipRect(0, 0, r.getScreenWidth(), r.getScreenHeight());
      enum Case { Hidden, Fixed, Directional, Qr, Gray, Inverted, OnePage };
      for (const auto test : {Hidden, Fixed, Directional, Qr, Gray, Inverted, OnePage}) {
        gpio.touch = test == Hidden;
        const bool directional = test == Directional;
        const bool qr = test == Qr;
        const bool follow = test != Fixed;
        r.setRenderMode(test == Gray ? GfxRenderer::GRAYSCALE_LSB : GfxRenderer::BW);
        display.inverted = test == Inverted;
        static constexpr int directions[][2] = {{2, 3}, {4, 5}, {3, 2}, {5, 4}};
        const int left = directional ? directions[o][0] : follow && o >= 2 ? 3 : 2;
        const int right = directional ? directions[o][1] : follow && o >= 2 ? 2 : 3;
        const XpUiRect clips[] = {{0, 770, 528, 22}, {0, 0, 22, 528}, {0, 0, 528, 22}, {770, 0, 22, 528}};
        XpButtonHintFacts facts{UI_10_FONT_ID,
                                SMALL_FONT_ID,
                                {0, 1, 2, 3},
                                {1, 0, 3, 2},
                                theme,
                                static_cast<uint8_t>(gpio.touch ? 0 : 40),
                                static_cast<uint8_t>(follow),
                                0,
                                0};
        const auto before = r.getClipRect();
        r.setClipRect(0, qr ? 770 : 0, 528, qr ? 22 : 792);
        display.pixels.fill(0x69);
        if (test == OnePage) {
          // Back, Left, Right, Confirm in physical order, with an empty Back label.
          const uint8_t order[] = {0, 2, 3, 1};
          std::copy_n(order, 4, facts.buttons);
          for (uint8_t i = 0; i < 4; ++i) facts.roles[i] = i;
        }
        auto reference = [&] {
          if (test == OnePage)
            native(r, labels[0], labels[left], labels[right], labels[1]);
          else
            native(r, labels[1], labels[0], labels[right], labels[left]);
        };
        reference();
        const auto expected = display.pixels;
        {
          PreparedScreenText nativeLabels(r);
          nativeLabels.beginPreparation();
          reference();
          assert(nativeLabels.finishPass() && nativeLabels.beginBand());
          display.pixels.fill(0x69);
          reference();
          assert(nativeLabels.finishPass());
          assert(display.pixels == expected);
        }
        r.setClipRect(before[0], before[1], before[2], before[3]);
        auto draw = [&] {
          XpPageTarget page{};
          r.pageTarget(page, false);
          xp_app_test_hints(&app, &page, &facts, input, directional ? 6 : 4, qr ? &clips[o] : nullptr, nullptr);
          assert(r.getOrientation() == orientation && r.getClipRect() == before);
        };
        display.pixels.fill(0x69);
        draw();
        assert(display.pixels == expected);
        PreparedScreenText prepared(r);
        prepared.beginPreparation();
        facts.prepared = 1;
        draw();
        assert(prepared.finishPass());
        assert(prepared.beginBand());
        facts.replaying = 1;
        display.pixels.fill(0x69);
        draw();
        assert(prepared.finishPass());
        assert(display.pixels == expected);
      }
    }
  }
  display.inverted = false;
}

int main(int argc, char** argv) {
  assert(argc == 2 || argc == 3);
  Fixture f;
  f.renderer.begin();
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {8, 10, 12, UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID})
    f.renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(f.renderer.getFontMap(), f.renderer.getSdCardFonts(), f.renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  f.renderer.setFontCacheManager(&cache);
  compareHints(f.renderer);
  if (argc == 3) {
    f.guard = true;
    guardScreens(f, argv[1]);
    return 0;
  }
  // Different line heights catch a count centered on the band instead of bottom-aligned.
  Fixture wifi;
  wifi.renderer.begin();
  static EpdFont small(&ubuntu_8_regular), large(&ubuntu_12_regular), largeBold(&ubuntu_12_bold);
  wifi.renderer.insertFont(SMALL_FONT_ID, EpdFontFamily(&small));
  wifi.renderer.insertFont(UI_10_FONT_ID, EpdFontFamily(&regular, &bold));
  wifi.renderer.insertFont(UI_12_FONT_ID, EpdFontFamily(&large, &largeBold));
  // A regular face without H or a replacement must leave the button at zero optical drop.
  Fixture missing;
  missing.renderer.begin();
  auto empty = ubuntu_12_regular;
  empty.intervalCount = 0;
  EpdFont noCapital(&empty);
  EpdGlyph decoded;
  assert(!noCapital.getGlyph('H', decoded));
  missing.renderer.insertFont(SMALL_FONT_ID, EpdFontFamily(&small));
  missing.renderer.insertFont(UI_12_FONT_ID, EpdFontFamily(&noCapital, &largeBold));
  bufferedHeaders(missing, true);
  for (int orientation = 0; orientation < 4; ++orientation) {
    wifi.renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    wifi.renderer.setClipRect(0, 0, wifi.renderer.getScreenWidth(), wifi.renderer.getScreenHeight());
    bufferedHeaders(wifi, true);
    f.renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    f.renderer.setClipRect(0, 0, f.renderer.getScreenWidth(), f.renderer.getScreenHeight());
    splash(f);
    bufferedHeaders(f);
    committedHeader(f);
    for (bool charging : {false, true}) {
      gpio.charging = charging;
      home(f, argv[1], f.renderer.getScreenWidth());
      lists(f);
      settings(f);
    }
  }
  assert(f.headerLeaves);
  printf("Matched %u header leaves with the native header\n", f.headerLeaves);
  printf("Matched %u lists with the Rust recorder, refused at %u of its blocks and %u of the fixture\n", f.rustScenes,
         f.rustRefusals, f.nativeRefusals);
}
