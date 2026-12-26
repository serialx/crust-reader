#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIIcon.h>
#include <PreparedGfxTarget.h>
#include <builtinFonts/all.h>
#include <xp_hal.h>

#include <cassert>
#include <cstdio>

#include "ParentHeader.h"
#include "ScreenHeap.h"
#include "TextProfile.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UIScale.h"
#include "components/icons/headerIcons.h"

namespace fui = freeink::ui;
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

#include "HeaderFixtureHardware.h"
#include "clock_methods.inc"

constexpr int cornerRadius = 6, hPaddingInSelection = 8, kBottomRadius = 15, kGuideFontId = SMALL_FONT_ID;
#include "theme_footers.inc"

// SidePixels uses the theme painters declared above.
#include "CaptionPixels.inc"
#include "PassivePixels.inc"
#include "SidePixels.inc"

static bool measureWrappedHeader = false;
void testWrappedHeader(const fui::DrawTarget& target) {
  if (!measureWrappedHeader) return;
  fui::TextStyle style{};
  style.maxLines = 3;
  const auto size = fui::measureWrappedText(target, "One two three four", style, 42);
  assert(size.width > 0 && size.height > target.lineHeight(style.font));
}

static uint64_t compareProfile(TextProfile profile, bool measureResidentHeader = false) {
  HalDisplay panel;
  panel.profileWidth = profile.width;
  panel.profileHeight = profile.height;
  assert(panel.getBufferSize() <= panel.pixels.size());
  BoardConfig::ACTIVE = {{profile.top, profile.right, profile.bottom, profile.left},
                         profile.headerOffset,
                         profile.radius,
                         profile.bottomRadius,
                         profile.statusOffset};
  gpio.touch = profile.touch;
  GfxRenderer renderer(panel);
  renderer.begin();
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);

  // FNV-1a over the 40 parent frames also detects errors shared by full paint and replay.
  uint64_t fingerprint = 14695981039346656037ULL;
  // Cover Grid uses Lyra for these screens, including its non-PSRAM fallback.
  for (auto* metrics : {&BaseMetrics::values, &RoundedRaffMetrics::values, &LyraMetrics::values,
                        &Lyra3CoversMetrics::values, &LyraMetrics::values}) {
    UITheme::metrics = metrics;
    for (int orientation = 0; orientation < 4; ++orientation) {
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
      const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
      renderer.setClipRect(0, 0, w, h);
      for (bool inverted : {false, true}) {
        panel.inverted = inverted;
        PreparedHeader header;
        halClock.reset();
        header.capture(renderer, Rect{0, 0, w, metrics->headerHeight}, "Название книги — أبجد هوز",
                       "English 中文 עברית", true);
        const auto paint = [&] {
          header.paint(renderer);
          if (measureResidentHeader && PreparedScreenText::replaying(renderer)) {
            int width, height;
            renderer.getFontMap().at(SMALL_FONT_ID).getTextDimensions("9", &width, &height);
          }
          const auto footer = metrics == &BaseMetrics::values          ? drawBaseHints
                              : metrics == &RoundedRaffMetrics::values ? RoundedRaffThemeDrawButtonHints
                                                                       : LyraThemeDrawButtonHints;
          footer(renderer, "Очень длинная кнопка Назад", "English العربية select", "한국어 아주 긴 레이블", "");
          const Rect r{5, h / 3, 109, 40};
          if (metrics == &BaseMetrics::values || metrics == &RoundedRaffMetrics::values)
            drawSubHeader(renderer, r, "Очень длинное название", nullptr);
          else
            LyraThemeDrawSubHeader(renderer, r, "Очень длинное название", nullptr);
          drawHelpText(renderer, Rect{0, h / 2, 99, 40}, "NoSpacesInThisLongHelperLabel");
          XpUiCommand command{};
          command.font = SMALL_FONT_ID;
          command.align = static_cast<uint8_t>(fui::TextAlign::Center);
          command.rect = {16, 120, 49, 55};
          const XpUiRect clip{0, 0, static_cast<int16_t>(w), static_cast<int16_t>(h)};
          renderer.drawUiText(command, clip, "Plain עברית");
          command.max_lines = 1;
          renderer.drawUiText(command, clip, "ОченьДлинноеСлово");
          command.rect.x += 60;
          command.max_lines = 3;
          renderer.drawUiText(command, clip, "wrap  words 中文 أبجد");
          command.rect.x += 60;
          renderer.drawUiText(command, clip, "7");
          fui::TextStyle style;
          style.rotation = fui::Rotation::CW90;
          style.align = fui::TextAlign::Right;
          const fui::Rect rotated{20, 210, 30, 38};
          const auto paintStyled = [&](fui::DrawTarget& target) {
            target.text(rotated, "Название книги", style);
            style.color = fui::Color::LightGray;
            target.text({52, 210, 30, 38}, "Gray", style);
          };
          if (PreparedScreenText::preparingOrReplaying(renderer)) {
            PreparedGfxTarget target(renderer, SMALL_FONT_ID, UI_12_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID);
            paintStyled(target);
          } else {
            fui::GfxRendererTarget target(renderer);
            target.setFont(0, SMALL_FONT_ID);
            paintStyled(target);
          }
          renderer.drawTextRotated90CW(SMALL_FONT_ID, 42, 95, "أبجد 7");
        };
        panel.pixels.fill(0x99);
        paint();
        const auto reference = panel.pixels;
        for (auto byte : reference) fingerprint = (fingerprint ^ byte) * 1099511628211ULL;
        PreparedScreenText runs(renderer);
        runs.beginPreparation();
        paint();
        assert(runs.finishPass());
        for (int repeat = 0; repeat < 2; ++repeat) {
          panel.pixels.fill(0x99);
          assert(runs.beginBand());
          paint();
          assert(runs.finishPass() && panel.pixels == reference);
        }
      }
    }
  }
  std::printf("%s %dx%d: 40 full-frame comparisons, each repainted twice\n", profile.name, profile.width,
              profile.height);
  return fingerprint;
}
extern "C" void* heap_caps_aligned_alloc(size_t, size_t, uint32_t);

int profileFontPixels(const char* profile, const char* backend, const char* path);

#include "HeaderFamily.inc"
#include "ThemeFamily.inc"
int main(int argc, char** argv) {
  if (argc == 2 && !strcmp(argv[1], "theme-family")) return themeFamily(false);
  if (argc == 2 && !strcmp(argv[1], "theme-fault")) return themeFamily(true);
  if (argc == 2 && !strcmp(argv[1], "passive")) {
    passivePanel(792, 528);
    passivePanel(800, 480);
    return 0;
  }
  if (argc == 3 && (!strcmp(argv[1], "header-family") || !strcmp(argv[1], "rust-family"))) {
    header_fixture::compareRust = !strcmp(argv[1], "rust-family");
    static int chosen;
    chosen = std::atoi(argv[2]);
    visitTextProfiles([](TextProfile p) {
      if (p.width == chosen && (p.width == 800 || p.width == 792)) {
        header_fixture::run(p);
        chosen = 0;
      }
    });
    assert(chosen == 0);
    return 0;
  }
  if (argc == 2 && !strcmp(argv[1], "side-pixels")) return sidePixels();
  if (argc == 3 && !strcmp(argv[1], "rust-captions")) return captionPixels(argv[2], true);
  if (argc == 3 && !strcmp(argv[1], "captions")) return captionPixels(argv[2]);
  if (argc == 4) return profileFontPixels(argv[1], argv[2], argv[3]);
  if (argc == 2) {
    if (!strcmp(argv[1], "wrapped-header")) {
      measureWrappedHeader = true;
      visitTextProfiles([](TextProfile profile) { compareProfile(profile); });
      return 0;
    }
    if (!strcmp(argv[1], "resident-header")) {
      visitTextProfiles([](TextProfile profile) { compareProfile(profile, true); });
      return 0;
    }
    if (!strcmp(argv[1], "bidi-fault")) {
      HalDisplay panel;
      GfxRenderer renderer(panel);
      PreparedUiLabel label;
      screenHeap::failAfter(0);
      screenHeap::beginPreparation();
      assert(!label.preparePlain(renderer, SMALL_FONT_ID, 0, 0, "עברית", true, EpdFontFamily::REGULAR, false));
      assert(screenHeap::injected() && screenHeap::preparationRequests() == 1);
      screenHeap::endPreparation();
      screenHeap::failAfter(SIZE_MAX);
      assert(label.preparePlain(renderer, SMALL_FONT_ID, 0, 0, "עברית", true, EpdFontFamily::REGULAR, false));
      return 0;
    }
    HalDisplay panel;
    GfxRenderer renderer(panel);
    screenHeap::beginBand();
    if (!strcmp(argv[1], "native-width")) {
      const auto provider = renderer.textProvider();
      xp_native_width(&provider, SMALL_FONT_ID, nullptr, 0, 0, -1);
    }
    if (!strcmp(argv[1], "width")) renderer.getTextWidth(SMALL_FONT_ID, "version");
    if (!strcmp(argv[1], "height")) renderer.getLineHeight(SMALL_FONT_ID);
    void* p = nullptr;
    if (!strcmp(argv[1], "malloc")) p = std::malloc(8);
    if (!strcmp(argv[1], "new")) p = ::operator new(8);
    if (!strcmp(argv[1], "nothrow-array")) p = ::operator new[](8, std::nothrow);
    if (!strcmp(argv[1], "rust")) p = heap_caps_aligned_alloc(16, 32, 0);
    screenHeap::endBand();
    // Keep the allocation observable even with Clang's new/delete elision.
    std::printf("%p\n", p);
    return 0;
  }
  // Captured at b25332463 in visitTextProfiles order.
  static constexpr uint64_t expected[] = {0x5ccae73010910da5ULL, 0x5ccae73010910da5ULL, 0x763523dd60d47485ULL,
                                          0xfa6af63b087ec775ULL, 0xfa6af63b087ec775ULL, 0x763523dd60d47485ULL,
                                          0xfa6af63b087ec775ULL, 0xfa6af63b087ec775ULL, 0xb7ff9979b90c8b61ULL,
                                          0xfa6af63b087ec775ULL};
  static size_t index = 0;
  visitTextProfiles([](TextProfile profile) {
    const auto fingerprint = compareProfile(profile);
    assert(index < std::size(expected) && fingerprint == expected[index]);
    ++index;
  });
  assert(index == std::size(expected));
}
