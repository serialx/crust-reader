#include <BidiUtils.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIGfxRenderer.h>
#include <GfxRenderer.h>
#include <PreparedGfxTarget.h>
#include <builtinFonts/all.h>
#include <fontIds.h>

#include <array>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

#include "../panel_reference/BandPaint.h"
#include "../ui_runtime/app_leaves.h"
#include "BandComparison.h"
#include "Trace.h"
#include "keyboard-layout-bindings.inc"
#include "legacy_keyboard_wire.h"
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}
extern "C" void xp_test_keyboard_key(const XpAppResources*, const XpUiCommand*, const XpUiKeyboardPaintKey*, uint8_t,
                                     bool, bool);
extern "C" void xp_app_test_text_paint(const XpAppResources*, const XpUiCommand*, XpUiRect, XpAppText);
static GfxRenderer* target;
static XpAppResources services;
static XpUiPlan* keyboardPlan;
extern "C" void* xp_test_keyboard_plan() { return keyboardPlan; }

// Fill a real plan up to the last fitting key. A further icon must refuse
// the plan, never silently lose the mask or draw into the current target.
static void checkIconLimit(GfxRenderer& renderer, HalDisplay& display) {
  XpPageTarget page{};
  renderer.pageTarget(page);
  const auto& target = page.glyphs;
  constexpr size_t budget = 24576;
  for (uint8_t kind : {1, 4, 7}) {
    XpUiKeyboardPaintKey icon{};
    icon.kind = kind;
    XpUiCommand key{};
    key.rect = {33, 47, 43, 56};
    key.paint = kind == 4;
    const auto paint = [&] { xp_test_keyboard_key(&services, &key, &icon, 0, false, false); };
    display.pixels.fill(0x5a);
    paint();
    const auto expected = display.pixels;
    display.pixels.fill(0x5a);
    assert(display.pixels != expected);
    keyboardPlan = xp_ui_plan_create(target.width, target.height, budget);
    assert(keyboardPlan);
    size_t count = 0;
    do {
      paint();
      assert(++count < budget);
    } while (xp_ui_plan_ready(keyboardPlan));
    assert(count > 1 && !xp_ui_plan_replay(keyboardPlan, &target));
    xp_ui_plan_drop(keyboardPlan);
    keyboardPlan = xp_ui_plan_create(target.width, target.height, budget);
    assert(keyboardPlan);
    for (size_t i = 1; i < count; ++i) paint();
    assert(xp_ui_plan_bytes(keyboardPlan) <= budget && xp_ui_plan_ready(keyboardPlan));
    assert(std::all_of(display.pixels.begin(), display.pixels.end(), [](uint8_t b) { return b == 0x5a; }));
    assert(xp_ui_plan_replay(keyboardPlan, &target));
    assert(display.pixels == expected);
    xp_ui_plan_drop(keyboardPlan);
    keyboardPlan = nullptr;
  }
}
void setOwnerTestRenderer(GfxRenderer&);
static XpAppText translated(uint16_t id) {
  const char* text = id == uint16_t(StrId::STR_OK_BUTTON)      ? "OK"
                     : id == uint16_t(StrId::STR_KEY_MODE_ABC) ? "abc"
                                                               : "?123";
  return {reinterpret_cast<const uint8_t*>(text), strlen(text)};
}
#define STR_OK_BUTTON "OK"
#define STR_KEY_MODE_ABC "abc"
#define STR_KEY_MODE_SYMBOLS "?123"
#define tr(x) x
namespace fui = freeink::ui;
class KeyboardEntryActivity {
 public:
  struct Bytes {
    std::unique_ptr<uint8_t[]> data;
    uint32_t capacity = 0;
    void grow(uint32_t n) {
      if (n > capacity) {
        data = std::make_unique<uint8_t[]>(n);
        capacity = n;
      }
    }
  };
  struct Arena {
    XpUiKeyboardState snapshot{};
    XpUiKeyboardTextSpan spans[64]{};
    uint16_t spanCapacity = 64;
    XpUiKeyboardPlacedKey rowKeys[16];
    Bytes raw, display, paintText;
  };
  GfxRenderer& renderer;
  XpUiKeyboardViewLayout layout{};
  std::unique_ptr<Arena> arena = std::make_unique<Arena>();
  explicit KeyboardEntryActivity(GfxRenderer& r) : renderer(r) {}
  static XpUiKeyboardLayouts layouts() { return ProductionKeyboardLayouts::layouts(); }
  void paintReference(const XpUiCommand&);
  void paintKey(const XpUiCommand& command) {
    const auto tables = layouts();
    const auto index = command.resource - 0x100;
    XpUiKeyboardPaintKey value{};
    const auto& state = arena->snapshot;
    assert(xp_ui_keyboard_paint_key(&state, &tables, index / 16, index % 16, &value));
    xp_test_keyboard_key(&services, &command, &value, state.layout, state.symbols,
                         state.symbols || (state.input_type == 2 && state.url_panel));
  }
  void paintRow(const XpUiCommand&);
  void paintText(const XpUiCommand&, XpUiRect);
  bool validText(uint32_t) const;
};
#include "keyboard-paint.inc"
enum class InputType { Text, Password, Url };
struct FieldRect {
  int x, y, width, height;
};
class OriginalField {
 public:
  GfxRenderer& renderer;
  XpUiKeyboardViewLayout l;
  std::string text;
  size_t cursorPos = 0;
  InputType inputType = InputType::Text;
  bool passwordVisible = false, cursorMode = false, togglePos = false;
  static size_t utf8Prev(const std::string&, size_t);
  static size_t utf8Next(const std::string&, size_t);
  std::string displayTextForCurrentState() const;
  int measureRange(std::string&, int, int) const;
  bool rangeIsRtl(std::string&, int, int) const;
  int lineBreakEnd(std::string&, int, int) const;
  void render();
};
#include "keyboard-field.inc"
int main() {
  HalDisplay display;
  GfxRenderer renderer(display);
  renderer.begin();
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompress;
  assert(decompress.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompress);
  renderer.setFontCacheManager(&cache);
  KeyboardEntryActivity owner(renderer);
  auto tables = owner.layouts();
  target = &renderer;
  setOwnerTestRenderer(renderer);
  services = appTestResources();
  services.translate = translated;
  services.line_height = [](int32_t font) -> int32_t { return target->getFontMap().data(font)->advanceY; };
  services.text_width = [](XpAppText text, int32_t font, uint8_t style) -> int32_t {
    std::string line(reinterpret_cast<const char*>(text.data), text.len);
    return target->getTextWidth(font, line.c_str(), static_cast<EpdFontFamily::Style>(style));
  };
  services.text_draw = [](const XpUiCommand* c, XpUiRect clip, XpAppText text) {
    if (PreparedScreenText::preparingOrReplaying(*target))
      target->drawUiText(*c, clip, reinterpret_cast<const char*>(text.data));
    else
      xp_app_test_text_paint(&services, c, clip, text);
  };
  // Exercise each actual SDK key in both ink directions, including scaled masks.
  unsigned comparisons = 0;
  for (int orientation = 0; orientation < 4; ++orientation) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
    checkIconLimit(renderer, display);
    for (uint8_t layout = 0; layout < keyboard_layouts::COUNT; ++layout)
      for (uint8_t layer = 0; layer < (layout == 0 ? 7 : 4); ++layer) {
        auto& state = owner.arena->snapshot;
        xp_ui_keyboard_init(&state, 0, 0, layer >= 4 ? 2 : 0, 1023, 0);
        state.layout = layout;
        state.shifted = layer & 1;
        state.symbols = layer == 2 || layer == 3;
        state.url_panel = layer == 6;
        state.show_language = 1;
        for (uint8_t row = 0; row < 5; ++row)
          for (uint8_t col = 0; col < 16; ++col) {
            XpUiKeyboardPaintKey value{};
            if (!xp_ui_keyboard_paint_key(&state, &tables, row, col, &value)) break;
            for (uint8_t selected : {0, 1}) {
              XpUiCommand key{};
              key.resource = 0x100 + 16 * row + col;
              key.rect = {33, 47, int16_t(orientation % 2 ? 23 : 43), int16_t(orientation % 2 ? 35 : 56)};
              key.paint = selected;
              display.pixels.fill(0x5a);
              owner.paintReference(key);
              const auto expected = display.pixels;
              display.pixels.fill(0x5a);
              owner.paintKey(key);
              if (expected != display.pixels) {
                fprintf(stderr, "Key mismatch orientation %d layout %u layer %u row %u col %u selected %u\n",
                        orientation, layout, layer, row, col, selected);
                std::abort();
              }
              ++comparisons;
            }
          }
      }
  }
  assert(comparisons > 10000);
  printf("%u key pixel comparisons passed\n", comparisons);
  XpUiPaint paint{&owner, nullptr, nullptr,
                  [](void* p, uint32_t id, uint32_t generation) -> uint8_t {
                    return generation == 1 && (id < 0x200 || static_cast<KeyboardEntryActivity*>(p)->validText(id));
                  },
                  [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
                    auto& owner = *static_cast<KeyboardEntryActivity*>(p);
                    if (c->resource >= 0x200)
                      owner.paintText(*c, clip);
                    else if (c->resource >= 0x100)
                      owner.paintRow(*c);
                  }};
  XpUiKeyboardMetrics metrics{
      &renderer,
      [](void* p, int32_t font, const uint8_t* s, uint32_t n, uint8_t mode) -> int32_t {
        if (mode == 2) return xp_bidi_paragraph_level(s, n, 0, n);
        auto provider = static_cast<GfxRenderer*>(p)->textProvider();
        return mode == 1 ? xp_native_advance(&provider, font, s, n, 0, 0, -1, 1)
                         : xp_native_width(&provider, font, s, n, 0, -1);
      },
      [](void* p, int32_t font) -> int32_t { return static_cast<GfxRenderer*>(p)->getLineHeight(font); }};
  std::array<XpUiCommand, 96> commands{};
  std::array<XpUiInteraction, 56> hits{};
  std::array<uint8_t, 4096> text{};
  XpUiKeyboardBuffer buffer{commands.data(), hits.data(), text.data(), 96, 56, 4096, owner.arena->spans, 64};
  auto compareBands = [&](const XpUiScene& scene, const auto& expected, int orientation) {
    display.pixels.fill(0x69);
    checkBandPaint(expected, 480, 100, 0xa5, [&](uint8_t* pixels, int row, int rows) {
      XpGlyphTarget target{pixels,
                           uint32_t(rows * 100),
                           800,
                           480,
                           100,
                           row,
                           rows,
                           {0, 0, renderer.getScreenWidth(), renderer.getScreenHeight()},
                           uint8_t(orientation),
                           0,
                           0,
                           1,
                           0};
      assert(renderer.drawUiScene(scene, target, &paint));
      assert(std::all_of(display.pixels.begin(), display.pixels.end(), [](uint8_t b) { return b == 0x69; }));
    });
  };
  for (int orientation = 0; orientation < 4; orientation++)
    for (uint8_t layout : {0, 4, 8, 9})
      for (uint8_t mode : {0, 1, 2}) {
        renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
        renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
        auto& state = owner.arena->snapshot;
        xp_ui_keyboard_init(&state, 0, 0, mode, 1023, 0);
        state.layout = layout;
        state.active_key = INT16_MIN;
        XpUiKeyboardViewLayout l{};
        l.screen = {0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
        l.content = l.screen;
        l.font = UI_12_FONT_ID;
        l.small_font = SMALL_FONT_ID;
        l.spacing = 8;
        l.header_height = 40;
        l.key_height = 56;
        l.hints_height = 40;
        l.key_spacing = 6;
        l.text_percent = 80;
        l.field_normal = 2;
        l.field_cursor = 3;
        l.field_end = -1;
        owner.layout = l;
        uint8_t raw[] = {0};
        XpUiScene scene{};
        assert(xp_ui_keyboard_view(&state, raw, raw, &tables, &l, &metrics, &buffer, &scene));
        assert(renderer.drawUiScene(scene, &paint));
        const auto expected = display.pixels;
        compareBands(scene, expected, orientation);
        compareChromeBands(renderer, display, scene, paint, 1, 2, "Keyboard");
        if (layout == 0 && mode == 0) {
          const char* remapped[] = {"Select", "« Back", "Right", "Left"};
          compareChromeBands(renderer, display, scene, paint, 1, 2, "Keyboard", false, -1, nullptr, remapped);
        }
      }
  enum class Cursor { Insert, Middle, Start, End };
  constexpr std::array standard{Cursor::Insert, Cursor::Middle};
  constexpr std::array endpoints{Cursor::Start, Cursor::End};
  // Force wrapping even with masked glyphs in landscape. Keep the last line visible.
  constexpr int narrowSize = 24;
  unsigned cases = 0;
  for (int orientation = 0; orientation < 4; ++orientation)
    for (int centered = 0; centered < 2; ++centered)
      for (int mode = 0; mode < 3; ++mode)
        for (int size : {0, 64, 1024, 3000, 5000, -1, -2, -3, narrowSize})
          for (Cursor cursor : size == narrowSize ? endpoints : standard) {
            renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
            renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
            XpUiKeyboardViewLayout l{};
            l.screen = {0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
            l.content = l.screen;
            l.font = UI_12_FONT_ID;
            l.small_font = SMALL_FONT_ID;
            l.spacing = 8;
            l.header_height = 40;
            l.key_height = 56;
            l.hints_height = 40;
            l.key_spacing = 6;
            l.text_percent = size == narrowSize ? 25 : 80;
            l.field_normal = 2;
            l.field_cursor = 3;
            l.field_end = -1;
            l.centered = centered;
            owner.layout = l;
            OriginalField old{renderer, l};
            const int fieldFull =
                ((l.content.w * l.text_percent / 100) /
                 renderer.getTextAdvanceX(UI_12_FONT_ID, "w", EpdFontFamily::REGULAR)) *
                    ((l.screen.h - l.header_height - 5 * l.spacing) / renderer.getLineHeight(UI_12_FONT_ID)) +
                1;
            old.text = std::string(size < 0 ? fieldFull : size, 'w');
            if (size == 5000) {
              old.text.clear();
              for (int i = 0; i < 2500; ++i) old.text += "\xcc\x81";
            }
            if (size == -2) old.text = "שלום אבג 12 abc";
            if (size == -3) old.text = "مرحبا بالعالم 12 abc";
            old.cursorMode = cursor != Cursor::Insert;
            old.cursorPos = old.text.size();
            if (cursor == Cursor::Middle) old.cursorPos /= 2;
            if (cursor == Cursor::Start) old.cursorPos = 0;
            while (old.cursorPos > 0 && old.cursorPos < old.text.size() &&
                   (uint8_t(old.text[old.cursorPos]) & 0xc0) == 0x80)
              --old.cursorPos;
            old.inputType = static_cast<InputType>(mode);
            old.render();
            const auto expected = display.pixels;
            auto& arena = *owner.arena;
            xp_ui_keyboard_init(&arena.snapshot, old.text.size(), 0, mode, 1, 0);
            arena.snapshot.cursor = old.cursorPos;
            arena.snapshot.cursor_mode = old.cursorMode;
            arena.raw.grow(old.text.size() + 1);
            arena.display.grow(old.text.size() + 1);
            memcpy(arena.raw.data.get(), old.text.c_str(), old.text.size() + 1);
            assert(xp_ui_keyboard_mask(&arena.snapshot, arena.raw.data.get(), arena.display.data.get(),
                                       arena.display.capacity));
            for (auto& span : arena.spans) span.raw = 255;
            XpUiScene scene{};
            assert(xp_ui_keyboard_view(&arena.snapshot, arena.raw.data.get(), arena.display.data.get(), &tables, &l,
                                       &metrics, &buffer, &scene));
            uint32_t longest = 0;
            for (const auto& span : arena.spans)
              if (span.raw <= 1) longest = std::max(longest, span.length);
            arena.paintText.grow(longest + 1);
            std::vector<XpUiCommand> field;
            for (unsigned i = 0; i < scene.command_count; ++i) {
              const auto c = scene.commands[i];
              if (c.resource >= 0x100 && c.resource < 0x200) break;
              if (c.kind == XP_UI_TEXT && c.font == SMALL_FONT_ID) continue;
              if (c.kind == XP_UI_BITMAP) continue;
              field.push_back(c);
            }
            scene.commands = field.data();
            scene.command_count = field.size();
            assert(renderer.drawUiScene(scene, &paint));
            if (display.pixels != expected) {
              printf("field mismatch orientation=%d centered=%d mode=%d size=%d cursor=%d longest=%u\n", orientation,
                     centered, mode, size, static_cast<int>(cursor), longest);
              fflush(stdout);
              return 1;
            }
            if (size == 3000 || size == 5000 || size < 0 || size == narrowSize) {
              compareBands(scene, expected, orientation);
            }
            ++cases;
          }
  printf("%u original C++ versus Rust field pixel cases (including 5KB combining marks)\n", cases);
  puts("48 keyboard scenes pass the guarded band differential in both polarities");
}
