#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <GfxRenderer.h>
#include <SdCardFont.h>
#include <builtinFonts/all.h>
#include <fontIds.h>
#include <xp_page_paint.h>
#include <xp_ui_boot.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstring>
#include <iostream>

#include "../panel_reference/BandPaint.h"
#include "BandComparison.h"
#include "Trace.h"
extern "C" uint8_t xp_app_test_message_commands(XpUiRect screen, int32_t font, uint8_t style, uint16_t text_len,
                                                int32_t width, int32_t height, XpUiCommand* out);
extern "C" uint8_t xp_app_test_scene_paint(const XpUiScene*, const XpUiPaint*);
#include <FreeInkUIGfxRenderer.h>
#include <PreparedTextLines.h>
#include <PreparedUiLabel.h>

namespace fui = freeink::ui;

static void checkNativeLines(GfxRenderer& renderer) {
  const auto measure = [](void* context, const char* text) {
    return static_cast<GfxRenderer*>(context)->getTextWidth(UI_10_FONT_ID, text);
  };
  for (const char* text : {"", " ", "   leading  trailing  ", "a  split  filenameeeee ", "a\nb", "Название книги",
                           "漢字한국어", "אבגד  English", "أبجد هوز"}) {
    for (int width : {0, 1, 9, 23, 67, 203}) {
      for (int lines : {1, 2, 3, 19}) {
        for (bool wrap : {false, true}) {
          const auto expected = wrap ? renderer.wrappedText(UI_10_FONT_ID, text, width, lines)
                                     : std::vector<std::string>{renderer.truncatedText(UI_10_FONT_ID, text, width)};
          const size_t capacity = PreparedTextLines::capacity(strlen(text), lines);
          std::vector<char> storage(capacity, char(0xaa));
          size_t count = 0;
          assert(
              PreparedTextLines::emit(text, width, lines, wrap, measure, &renderer, storage.data(), capacity, count));
          assert(count == expected.size());
          const char* next = storage.data();
          for (const auto& entry : expected) {
            assert(entry == next);
            next += entry.size() + 1;
          }
        }
      }
    }
  }
  const auto columns = [](void*, const char* text) {
    int count = 0;
    for (; *text; ++text) count += (static_cast<uint8_t>(*text) & 0xc0) != 0x80;
    return count;
  };
  char exact[10];
  size_t count;
  assert(PreparedTextLines::emit("ABCDE", 3, 1, false, columns, nullptr, exact, sizeof(exact), count));
  assert(count == 1 && std::strcmp(exact, "A…") == 0);
  assert(!PreparedTextLines::emit("ABCDE", 3, 1, false, columns, nullptr, exact, 2, count) && count == 0);
}

void testPreparedLabels(GfxRenderer& renderer, HalDisplay& display) {
  const auto original = display.pixels;
  const auto orientation = renderer.getOrientation();
  const auto polarity = display.inverted;
  const auto clip = renderer.getClipRect();
  for (int direction = 0; direction != 4; ++direction) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(direction));
    renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
    for (bool inverted : {false, true}) {
      display.inverted = inverted;
      for (const char* text : {"", "7", "W", "ABCDE", "  two  words  ", "a\nnew line", "Название книги", "한국어",
                               "أبجد هوز", "עברית English"}) {
        for (uint8_t lines : {0, 1, 3}) {
          for (bool rotated : {false, true}) {
            if (rotated && lines == 0) continue;
            for (uint8_t align : {0, 1, 2}) {
              XpUiCommand c{};
              c.font = UI_10_FONT_ID;
              c.paint = inverted;
              c.style = lines & 1;
              c.align = align;
              c.rect = {15, 35, 28, 44};
              if (text[0] == 'W') c.rect.w = 1;
              c.max_lines = lines;
              display.pixels.fill(0x99);
              if (rotated) {
                fui::GfxRendererTarget target(renderer);
                target.setFont(0, c.font);
                fui::TextStyle style;
                style.align = static_cast<fui::TextAlign>(align);
                style.rotation = fui::Rotation::CW90;
                style.color = inverted ? fui::Color::White : fui::Color::Black;
                style.maxLines = lines;
                style.bold = c.style;
                target.text({c.rect.x, c.rect.y, c.rect.w, c.rect.h}, text, style);
              } else {
                renderer.drawUiText(c,
                                    {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                                     static_cast<int16_t>(renderer.getScreenHeight())},
                                    text);
              }
              const auto expected = display.pixels;
              PreparedUiLabel run;
              assert(run.prepare(renderer, c, text, rotated));
              display.pixels.fill(0x99);
              run.draw(renderer);
              assert(display.pixels == expected);
              if (rotated) continue;
              c.kind = XP_UI_TEXT;
              c.text_len = strlen(text);
              XpUiCommand commands[] = {c, c};
              commands[0].text_start = c.text_len;
              commands[0].text_len = 0;
              const XpUiScene scene{commands, reinterpret_cast<const uint8_t*>(text), nullptr, 0,
                                    2,        static_cast<uint16_t>(c.text_len + 1)};
              display.pixels.fill(0x99);
              const auto* fonts = renderer.getFontMap().raw();
              assert(xp_font_screen_begin(fonts));
              assert(xp_app_test_scene_paint(&scene, nullptr));
              assert(display.pixels == expected);
              assert(xp_font_screen_seal(fonts));
              PreparedScreenText sequence(renderer);
              sequence.beginPreparation();
              assert(xp_app_test_scene_paint(&scene, nullptr));
              assert(sequence.finishPass());
              for (int pass = 0; pass < 2; ++pass) {
                display.pixels.fill(0x99);
                assert(sequence.beginBand());
                // A native empty label must consume the first Rust slot before the real label.
                assert(PreparedScreenText::replayNext(renderer));
                auto tail = scene;
                ++tail.commands;
                --tail.command_count;
                assert(xp_app_test_scene_paint(&tail, nullptr));
                assert(sequence.finishPass());
                assert(display.pixels == expected);
              }
              assert(xp_font_screen_end(fonts));
            }
          }
        }
      }
    }
  }
  renderer.setOrientation(orientation);
  renderer.setClipRect(clip[0], clip[1], clip[2], clip[3]);
  display.inverted = polarity;
  display.pixels = original;
}
void testCrashBands(GfxRenderer&, HalDisplay&);
void setOwnerTestRenderer(GfxRenderer&);
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

static void compareLowHeapRows(GfxRenderer& renderer, HalDisplay& display) {
  const char first[] = "אבגדהוזחטיכל";
  const char second[] = "תשרקצפעסנמלכ";
  assert(renderer.resolveTextFontId(UI_10_FONT_ID, first, EpdFontFamily::REGULAR) == 154);
  uint8_t text[sizeof(first) + sizeof(second)];
  memcpy(text, first, sizeof(first));
  memcpy(text + sizeof(first), second, sizeof(second));
  XpUiCommand commands[3]{};
  commands[0].kind = XP_UI_CLEAR;
  commands[1].kind = XP_UI_TEXT;
  commands[1].font = UI_10_FONT_ID;
  commands[1].rect = {20, 30, 650, 56};
  commands[1].text_len = sizeof(first) - 1;
  commands[2] = commands[1];
  commands[2].rect.y = 110;
  commands[2].text_start = sizeof(first);
  commands[2].text_len = sizeof(second) - 1;
  XpUiScene scene{commands, text, nullptr, 0, 3, sizeof(text)};
  const auto originalHeap = ESP.freeHeap;
  ESP.freeHeap = 12000;
  compareSceneBands(renderer, display, scene);
  ESP.freeHeap = originalHeap;
}

int main(int argc, char** argv) {
  HalDisplay display;
  GfxRenderer renderer(display);
  renderer.begin();
  setOwnerTestRenderer(renderer);
  // Use the ASCII interval of the primary in the SD fixtures so the real fallback path is exercised.
  auto primary = ubuntu_10_regular;
  if (argc > 1) primary.intervalCount = 1;
  EpdFont regular(&primary), bold(&ubuntu_10_bold);
  renderer.insertFont(UI_10_FONT_ID, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  if (argc == 1) {
    renderer.insertFont(UI_12_FONT_ID, EpdFontFamily(&regular, &bold));
    renderer.insertFont(SMALL_FONT_ID, EpdFontFamily(&regular, &bold));
    testCrashBands(renderer, display);
  }
  SdCardFont sd;
  if (argc > 1) {
    assert(sd.load(argv[1]));
    constexpr int fallback = 154;
    renderer.insertFont(fallback,
                        EpdFontFamily(sd.getEpdFont(0), sd.getEpdFont(1), sd.getEpdFont(2), sd.getEpdFont(3)));
    renderer.registerSdCardFont(fallback, &sd);
    renderer.setFallbackFont(UI_10_FONT_ID, fallback);
    if (strstr(argv[1], "Hebrew")) compareLowHeapRows(renderer, display);
    const char* probe = strstr(argv[1], "Arabic") ? "أبجد" : "אבגד";
    assert(renderer.resolveTextFontId(UI_10_FONT_ID, probe, EpdFontFamily::REGULAR) == fallback);
  }
  checkNativeLines(renderer);
  testPreparedLabels(renderer, display);
  struct Owner {
    GfxRenderer* renderer;
    const char* text;
  } owner{&renderer, "العربية — Été — Ελληνικά"};
  const XpUiPaint resources{&owner, nullptr, nullptr,
                            [](void*, uint32_t h, uint32_t g) -> uint8_t { return h == 1 && g == 1; },
                            [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
                              auto& owner = *static_cast<Owner*>(p);
                              owner.renderer->drawUiText(*c, clip, owner.text);
                            }};
  for (const char* text : {"Résumé / עברית / Україна", "עברית", "العربية", "אבגדהוזחטיכלמנסעפצקרשת",
                           "أبجد هوز حطي كلمن سعفص قرشت ثخذ ضظغ"}) {
    const char* segments[] = {text, owner.text};
    const size_t lengths[] = {strlen(text) + 1, strlen(owner.text) + 1};
    renderer.ensureSdCardFontReady(UI_10_FONT_ID, segments, lengths, 2, true, true, 15, true);
    for (int orientation = 0; orientation < 4; ++orientation) {
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
      renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
      XpUiCommand commands[4]{};
      commands[0].kind = XP_UI_CLEAR;
      commands[1].kind = XP_UI_FILL;
      commands[1].rect = {5, 7, 151, 63};
      commands[1].paint = 2;
      commands[2].kind = XP_UI_TEXT;
      commands[2].rect = {13, 34, 0, 0};
      commands[2].font = UI_10_FONT_ID;
      commands[2].text_len = strlen(text);
      commands[3].kind = XP_UI_TEXT_HANDLE;
      commands[3].rect = {9, 102, 320, 90};
      commands[3].font = UI_10_FONT_ID;
      commands[3].max_lines = 2;
      commands[3].resource = 1;
      commands[3].generation = 1;
      XpUiScene scene{commands, reinterpret_cast<const uint8_t*>(text),  nullptr, 1,
                      4,        static_cast<uint16_t>(strlen(text) + 1), 0,       XP_UI_NONE,
                      0};
      assert(renderer.drawUiScene(scene, &resources));
      const auto expected = display.pixels;
      display.pixels.fill(0x69);
      assert(xp_app_test_scene_paint(&scene, &resources));
      assert(display.pixels == expected);
      auto compareScene = [&](const XpUiScene& presentation, const XpUiPaint* services, const auto& expected) {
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
                               static_cast<uint8_t>(orientation),
                               0,
                               0,
                               1,
                               0};
          assert(renderer.drawUiScene(presentation, target, services));
          assert(std::all_of(display.pixels.begin(), display.pixels.end(), [](uint8_t b) { return b == 0x69; }));
        });
      };
      compareScene(scene, &resources, expected);
      // Message layout still agrees with the C++ placement for multilingual text.
      XpUiRect screen{0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                      static_cast<int16_t>(renderer.getScreenHeight())};
      XpUiCommand message[2]{};
      assert(xp_app_test_message_commands(screen, UI_10_FONT_ID, 0, strlen(text),
                                          renderer.getTextWidth(UI_10_FONT_ID, text),
                                          renderer.getLineHeight(UI_10_FONT_ID), message));
      XpUiScene messageScene{message, reinterpret_cast<const uint8_t*>(text),  nullptr, 0,
                             2,       static_cast<uint16_t>(strlen(text) + 1), 0,       XP_UI_NONE,
                             0};
      assert(renderer.drawUiScene(messageScene));
      const auto messagePixels = display.pixels;
      renderer.clearScreen();
      renderer.drawText(UI_10_FONT_ID, (screen.w - renderer.getTextWidth(UI_10_FONT_ID, text)) / 2,
                        (screen.h - renderer.getLineHeight(UI_10_FONT_ID)) / 2, text);
      assert(display.pixels == messagePixels);
      compareScene(messageScene, nullptr, messagePixels);

      XpUiBootLayout blank{};
      blank.view = XP_UI_BOOT_BLANK;
      blank.screen = screen;
      XpUiCommand clear{};
      XpUiBuffer buffer{&clear, nullptr, 1, 0};
      XpUiBootMetrics metrics{nullptr, [](void*, uint32_t, int32_t, uint8_t) -> int32_t { return 0; }};
      XpUiScene sleep{};
      assert(xp_ui_boot_view(&blank, &metrics, &buffer, &sleep));
      assert(renderer.drawUiScene(sleep));
      const auto blankPixels = display.pixels;
      compareScene(sleep, nullptr, blankPixels);
      if (argc == 1) {
        compareChromeBands(renderer, display, messageScene, {}, UINT32_MAX, 1001, nullptr);
      } else {
        compareSceneBands(renderer, display, messageScene);
      }
    }
  }
  std::cout << "Mixed clear/geometry/text/resource scene: full frame == guarded forward and reverse bands in all "
               "orientations; multilingual "
               "message parity passed\n";
}
