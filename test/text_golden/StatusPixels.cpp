#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <GfxRenderer.h>
#include <SdCardFont.h>
#include <builtinFonts/all.h>
#include <components/icons/bookmark.h>
#include <fontIds.h>
#include <xp_epub_session.h>
#include <xp_page_paint.h>
#include <xp_status_preview.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <string>

#include "../panel_reference/PageTargetBands.h"
#include "StatusFixture.inc"
#include "Trace.h"
extern "C" size_t xp_test_live_allocations();
extern "C" size_t xp_test_allocation_attempts();
extern "C" void xp_test_fail_allocation_after(size_t);
extern "C" uint8_t xp_app_test_reader_status(const XpEpubStatusFacts*, const XpEpubStatus*);
extern "C" bool xp_app_test_committed_status(XpEpubStatusFacts*, const XpEpubStatus*, void (*)(XpEpubStatusFacts*),
                                             uint8_t);
static const XpGlyphTarget* bandOverride;
extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  target->pageTarget(*out, false);
  if (bandOverride) out->glyphs = *bandOverride;
  return target->getFontCacheManager() != nullptr;
}
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}
struct Side {
  HalDisplay display;
  GfxRenderer renderer{display};
  FontCacheManager cache{renderer.getFontMap()};
  SdCardFont sd;
  Side(const char* font, bool primary, int width = HalDisplay::DISPLAY_WIDTH, int height = HalDisplay::DISPLAY_HEIGHT) {
    display.profileWidth = width;
    display.profileHeight = height;
    assert(display.getBufferSize() <= display.pixels.size());
    renderer.begin();
    static EpdFont small(&ubuntu_8_regular), estimate(&ubuntu_10_regular);
    renderer.insertFont(SMALL_FONT_ID, EpdFontFamily(&small));
    renderer.insertFont(UI_10_FONT_ID, EpdFontFamily(&estimate));
    renderer.setFontCacheManager(&cache);
    if (font) {
      assert(sd.load(font));
      renderer.insertFont(-99, EpdFontFamily(sd.getEpdFont(0), sd.getEpdFont(1), sd.getEpdFont(2), sd.getEpdFont(3)));
      renderer.registerSdCardFont(-99, &sd);
      renderer.setFallbackFont(SMALL_FONT_ID, -99);
      if (primary) {
        renderer.insertFont(SMALL_FONT_ID,
                            EpdFontFamily(sd.getEpdFont(0), sd.getEpdFont(1), sd.getEpdFont(2), sd.getEpdFont(3)));
        renderer.registerSdCardFont(SMALL_FONT_ID, &sd);
      }
    }
  }
  void orient(int orientation) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
  }
};
static size_t comparisons = 0;
static void compare(const std::array<uint8_t, HalDisplay::BUFFER_SIZE>& expected,
                    const std::array<uint8_t, HalDisplay::BUFFER_SIZE>& actual, const char* phase, size_t test) {
  if (expected != actual) {
    auto i = std::mismatch(expected.begin(), expected.end(), actual.begin()).first - expected.begin();
    std::cerr << "case " << test << " " << phase << " first byte " << i << " expected " << int(expected[i])
              << " actual " << int(actual[i]) << "\n";
    std::abort();
  }
  ++comparisons;
}
extern "C" void xp_epub_test_shade(int32_t, int32_t, int32_t, int32_t, XpUiPlan*);
static void checkClippingShade(Side& native, Side& rust) {
  for (int orientation = 0; orientation < 4; ++orientation) {
    for (auto* side : {&native, &rust}) {
      side->orient(orientation);
      side->renderer.setClipRect(5, 7, 201, 137);
      side->display.pixels.fill(0x69);
    }
    target = &rust.renderer;
    const XpUiRect rects[] = {{-3, 2, 109, 98}, {159, 85, 190, 120}, {119, 23, 2, 83}, {8, 7, 0, 8}};
    auto paint = [&](XpUiPlan* plan) {
      for (auto r : rects) xp_epub_test_shade(r.x, r.y, r.w, r.h, plan);
    };
    auto* plan = xp_ui_plan_create(HalDisplay::DISPLAY_WIDTH, HalDisplay::DISPLAY_HEIGHT, 24576);
    assert(plan);
    {
      auto scan = rust.cache.createPrewarmScope();
      paint(nullptr);
      paint(plan);
      assert(xp_ui_plan_ready(plan) && native.display.pixels == rust.display.pixels);
      scan.endScanAndPrewarm();
    }
    for (auto r : rects) native.renderer.fillRectDither(r.x, r.y, r.w, r.h, Color::LightGray);
    paint(nullptr);
    assert(native.display.pixels == rust.display.pixels);
    checkPageTargetBands(rust, native.display.pixels, bandOverride, [&] { paint(nullptr); });
    checkPageTargetBands(rust, native.display.pixels, bandOverride,
                         [&] { assert(xp_ui_plan_replay(plan, bandOverride)); });
    xp_epub_test_shade(32768, 1, 1, 1, plan);
    assert(!xp_ui_plan_ready(plan));
    xp_ui_plan_drop(plan);
  }
}
// The frozen status code in status_native.inc selects one of two battery fills.
// Three Covers inherits Lyra and RoundedRaff inherits Classic.
static void batteryPixels(int width, int height) {
  Side native(nullptr, false, width, height), rust(nullptr, false, width, height);
  SETTINGS.value = {false, false, 2, true, true, 0, false, 2, 0, 0};
  XpEpubStatus value{};
  value.title = {reinterpret_cast<const uint8_t*>(""), 0};
  for (int kind : {0, 1, 2, 3}) {
    active = kind == 1 || kind == 2 ? static_cast<BaseTheme*>(&lyra) : &classic;
    UITheme::getInstance().metrics.batteryWidth = active == &lyra ? 16 : 15;
    for (int orientation = 0; orientation < 4; ++orientation) {
      native.orient(orientation);
      rust.orient(orientation);
      for (bool inverted : {false, true}) {
        native.display.inverted = rust.display.inverted = inverted;
        for (bool charging : {false, true}) {
          gpio.charging = charging;
          for (int percent : {0, 10, 11, 40, 41, 70, 71, 99, 100}) {
            powerManager.percent = percent;
            native.display.pixels.fill(0x69);
            rust.display.pixels.fill(0x69);
            BaseTheme::drawStatusBar(native.renderer, 0, 0, 0, "", 0, 0, true, false, false);
            target = &rust.renderer;
            XpEpubStatusFacts facts{};
            readFacts(&facts, XP_EPUB_STATUS_LIVE);
            assert(facts.battery_percent == percent && facts.charging == charging);
            assert(xp_app_test_reader_status(&facts, &value));
            compare(native.display.pixels, rust.display.pixels, "battery", comparisons);
          }
        }
      }
    }
  }
  auto& pixels = rust.display.pixels;
  auto ink = std::find_if(pixels.begin(), pixels.end(), [](uint8_t b) { return b != 0x69; });
  assert(ink != pixels.end());
  *ink ^= 1;
  assert(native.display.pixels != pixels);
}

int main(int argc, char** argv) {
  if (argc == 2 && std::string(argv[1]) == "--battery") {
    batteryPixels(792, 528);
    batteryPixels(800, 480);
    assert(comparisons == 1152);
    return 0;
  }
  const bool primary = argc > 2 && std::string(argv[2]) == "primary";
  Side native(argc > 1 ? argv[1] : nullptr, primary), rust(argc > 1 ? argv[1] : nullptr, primary);
  if (argc == 1) checkClippingShade(native, rust);
  if (argc == 2) assert(rust.renderer.resolveTextFontId(SMALL_FONT_ID, "한글", EpdFontFamily::REGULAR) == -99);
  for (int orientation = 0; orientation < 4; ++orientation) {
    native.orient(orientation);
    auto& r = native.renderer;
    auto& spec = SETTINGS.value;
    spec.showChapterPageCount = spec.showBookProgressPercent = spec.showBattery = spec.showBatteryPercent = true;
    spec.clockMode = CrossPointSettings::STATUS_BAR_CLOCK_LEFT;
    spec.progressBarMode = CrossPointSettings::STATUS_BAR_PROGRESS_BAR::BOOK_PROGRESS;
    spec.progressBarHeightPx = 2;
    SETTINGS.statusBarTitle = CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE;
    powerManager.change = true;
    for (bool inverted : {false, true}) {
      native.display.inverted = inverted;
      powerManager.samples = gpio.samples = halClock.samples = 0;
      r.clearScreen();
      BaseTheme::drawStatusBar(r, 75, 8, 32, tr(STR_EXAMPLE_BOOK), 40, 0, false, false, false);
      r.drawCenteredText(UI_10_FONT_ID, r.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() - 80,
                         tr(STR_PREVIEW));
      auto reference = native.display.pixels;
      assert(powerManager.samples == 2 && gpio.samples == 1 && halClock.samples == 1);
      if (!inverted && !primary) {
        target = &r;
        XpEpubStatusFacts facts{};
        readFacts(&facts, XP_EPUB_STATUS_PREPARE);
        facts.screen_height -= 40;
        XpPageTarget page{};
        r.pageTarget(page);
        const auto* title = tr(STR_EXAMPLE_BOOK);
        auto* prepared = xp_ui_status_preview(&facts, {reinterpret_cast<const uint8_t*>(title), strlen(title)}, &page);
        assert(prepared);
        facts.battery_percent = 57;
        facts.charging = gpio.isUsbConnected();
        facts.clock_valid =
            halClock.formatTime(reinterpret_cast<char*>(facts.clock), sizeof(facts.clock), facts.clock_12h);
        xp_ui_status_preview_commit(prepared, &facts, 100);
        r.clearScreen();
        r.drawCenteredText(UI_10_FONT_ID, r.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() - 80,
                           tr(STR_PREVIEW));
        xp_ui_status_preview_paint(prepared, &page.glyphs);
        compare(reference, native.display.pixels, "settings preview", orientation);
        xp_ui_status_preview_drop(prepared);
      }
      powerManager.samples = gpio.samples = halClock.samples = 0;
      PreparedStatusPreview preview;
      r.clearScreen();
      preview.paint(r);
      assert(native.display.pixels == reference && preview.batteryPercent == 57 && preview.layoutPercent == 100);
      constexpr int rows = 17, height = HalDisplay::DISPLAY_HEIGHT, stride = HalDisplay::DISPLAY_WIDTH_BYTES;
      constexpr int count = (height + rows - 1) / rows;
      std::array<uint8_t, rows * stride + 2> band;
      for (int pass = 0; pass < 3; ++pass) {
        for (int i = 0; i < count; ++i) {
          const int index = pass == 0 ? i : pass == 1 ? count - i - 1 : i % 2 ? count - 1 - i / 2 : i / 2;
          int y = index * rows, n = std::min(rows, height - y);
          band.fill(0xad);
          r.beginStripTarget(band.data() + 1, y, n);
          r.clearScreen();
          preview.paint(r);
          r.endStripTarget();
          assert(std::equal(band.begin() + 1, band.begin() + 1 + n * stride, reference.begin() + y * stride));
          assert(band.front() == 0xad && band[1 + n * stride] == 0xad);
        }
      }
      assert(powerManager.samples == 2 && gpio.samples == 1 && halClock.samples == 1);
    }
  }
  powerManager.change = false;
  size_t test = 0;
  bool unknownProgress = false;
  auto exercise = [&](int orientation, const std::string& title, bool strips, bool scan) {
    native.orient(orientation);
    rust.orient(orientation);
    XpEpubStatus value{};
    value.page = 17;
    value.pages = 41;
    value.book_progress = unknownProgress ? -1.0f : 42.5f;
    value.building = test % 2;
    value.bookmarked = (test / 2) % 2;
    value.y_offset = (test / 4) % 2 ? 5 : 0;
    value.title = {reinterpret_cast<const uint8_t*>(title.data()), static_cast<uint32_t>(title.size())};
    auto drawNative = [&] {
      const bool showPercent = SETTINGS.value.showBookProgressPercent;
      SETTINGS.value.showBookProgressPercent = showPercent && !unknownProgress;
      BaseTheme::drawStatusBar(native.renderer, unknownProgress ? 0.0f : value.book_progress, value.page, value.pages,
                               title, 0, value.y_offset, true, value.bookmarked, value.building);
      SETTINGS.value.showBookProgressPercent = showPercent;
    };
    auto drawRust = [&] {
      target = &rust.renderer;
      XpEpubStatusFacts facts{};
      readFacts(&facts, XP_EPUB_STATUS_LIVE);
      xp_app_test_reader_status(&facts, &value);
    };
    native.display.pixels.fill(0x69);
    rust.display.pixels.fill(0x69);
    if (scan) {
      auto ns = native.cache.createPrewarmScope();
      auto rs = rust.cache.createPrewarmScope();
      drawNative();
      drawRust();
      compare(native.display.pixels, rust.display.pixels, "scan", test);
      ns.endScanAndPrewarm();
      rs.endScanAndPrewarm();
      native.display.pixels.fill(0x69);
      rust.display.pixels.fill(0x69);
      drawNative();
      drawRust();
      compare(native.display.pixels, rust.display.pixels, "after scan", test);
    } else {
      drawNative();
      drawRust();
      compare(native.display.pixels, rust.display.pixels, "draw", test);
    }
    if (strips) {
      auto expected = native.display.pixels;
      checkPageTargetBands(rust, expected, bandOverride, drawRust);
    }
    ++test;
  };
  auto& s = SETTINGS.value;
  for (int orient = 0; orient < 4; ++orient)
    for (int style = 0; style < 2; ++style)
      for (int bits = 0; bits < 32; ++bits)
        for (int title = 0; title < 3; ++title)
          for (int clock = 0; clock < 3; ++clock)
            for (int bar = 0; bar < 3; ++bar)
              for (int thick = 0; thick < 3; ++thick) {
                s.showChapterPageCount = bits & 1;
                s.showBookProgressPercent = bits & 2;
                s.showBattery = bits & 4;
                s.showBatteryPercent = bits & 8;
                s.clock12h = bits & 16;
                s.titleMode = title;
                s.clockMode = clock;
                s.progressBarMode = bar;
                s.progressBarHeightPx = bar == 2 ? 0 : (thick + 1) * 2;
                active = style ? static_cast<BaseTheme*>(&lyra) : &classic;
                UITheme::getInstance().metrics.batteryWidth = active == &lyra ? 16 : 15;
                BoardConfig::ACTIVE.viewableInsets = {3, 5, 7, 9};
                BoardConfig::ACTIVE.bottomCornerRadius = test % 2 ? 24 : 0;
                BoardConfig::ACTIVE.statusBarOffsetY = test % 2 ? -2 : 0;
                gpio.charging = test % 3 == 0;
                exercise(orient, title == 2 ? "" : "A chapter title for this book", false, true);
              }
  for (int orientation = 0; orientation < 4; ++orientation)
    for (int style = 0; style < 2; ++style)
      for (const char* title : {"", "Short",
                                "This is a very long chapter title that must be truncated to fit between two busy "
                                "status clusters and remain readable",
                                "עברית العربية", "한글 제목 — 읽기", "W"}) {
        active = style ? static_cast<BaseTheme*>(&lyra) : &classic;
        UITheme::getInstance().metrics.batteryWidth = style ? 16 : 15;
        s = {true, true, 1, true, true, 2, false, 0, 6, 0};
        exercise(orientation, title, true, true);
      }
  // Nonpositive title space, ellipsis-only fit, RTC probe/format failure, and fill thresholds.
  for (int orientation = 0; orientation < 4; ++orientation)
    for (int style = 0; style < 2; ++style) {
      active = style ? static_cast<BaseTheme*>(&lyra) : &classic;
      UITheme::getInstance().metrics.batteryWidth = style ? 16 : 15;
      for (int state = 0; state < 3; ++state)
        for (int percent : {0, 10, 11, 40, 41, 70, 71, 100}) {
          halClock.available = state != 0;
          halClock.valid = state != 1;
          powerManager.percent = percent;
          gpio.charging = state == 1;
          s = {true, true, 1, true, true, 2, true, 1, 4, 0};
          exercise(orientation, "A deliberately long title for edge cases", true, true);
        }
      halClock.available = halClock.valid = true;
      s = {false, false, 1, false, false, 0, false, 2, 0, 0};
      native.orient(orientation);
      rust.orient(orientation);
      // With no clusters the title reservation is 60 pixels, plus horizontal margins.
      const int width = rust.renderer.getScreenWidth();
      BoardConfig::ACTIVE.viewableInsets = {0, 0, 0, 0};
      // Set all insets equally so the rotated left+right sum is unchanged.
      const int inset = (width - 70 - 2) / 2;
      BoardConfig::ACTIVE.viewableInsets = {inset, inset, inset, inset};
      assert(rust.renderer.truncatedText(SMALL_FONT_ID, "WWWW", 2) == "…");
      exercise(orientation, "WWWW", true, true);
      BoardConfig::ACTIVE.viewableInsets = {width, width, width, width};
      exercise(orientation, "No positive title width", true, true);
    }
  BoardConfig::ACTIVE.viewableInsets = {};
  // Unknown whole-book progress omits only its text/bar; chapter progress remains usable.
  unknownProgress = true;
  for (int orientation = 0; orientation < 4; ++orientation)
    for (int style = 0; style < 2; ++style)
      for (bool count : {false, true})
        for (uint8_t bar = 0; bar < 3; ++bar) {
          active = style ? static_cast<BaseTheme*>(&lyra) : &classic;
          UITheme::getInstance().metrics.batteryWidth = style ? 16 : 15;
          s = {count, true, 1, true, true, 2, false, bar, 4, 0};
          exercise(orientation, "", true, true);
        }
  // Fail the actual Rust title allocation before font work, then verify recovery.
  target = &rust.renderer;
  s = {false, false, 1, false, false, 0, false, 2, 0, 0};
  XpEpubStatusFacts facts{};
  readFacts(&facts, XP_EPUB_STATUS_LIVE);
  const char* longTitle = "This title needs fallible terminated storage";
  XpEpubStatus value{};
  value.title = {reinterpret_cast<const uint8_t*>(longTitle), static_cast<uint32_t>(strlen(longTitle))};
  rust.display.pixels.fill(0x69);
  auto untouched = rust.display.pixels;
  auto live = xp_test_live_allocations();
  xp_test_fail_allocation_after(0);
  assert(!xp_app_test_reader_status(&facts, &value));
  assert(xp_test_allocation_attempts() == 1 && xp_test_live_allocations() == live);
  assert(rust.display.pixels == untouched);
  xp_test_fail_allocation_after(SIZE_MAX);
  assert(xp_app_test_reader_status(&facts, &value));
  assert(rust.display.pixels != untouched);
  // A speculative read at expiry must leave the next due poll to the ordinary renderer.
  s = {false, false, 2, true, true, 0, false, 0, 0, 0};
  value = {};
  powerManager.useGauge = true;
  auto sampleFooter = [&](bool attempt, bool firstGaugeOk, uint16_t targetPercent) {
    powerManager.cache = {80, 1000};
    powerManager.checkedReads = 0;
    powerManager.now = 2499;
    readFacts(&facts, XP_EPUB_STATUS_LIVE);
    assert(facts.battery_percent == 80 && powerManager.checkedReads == 0);
    powerManager.now = 2500;
    powerManager.gaugeOk = firstGaugeOk;
    powerManager.percent = 81;
    if (attempt) {
      readFacts(&facts, XP_EPUB_STATUS_PREPARE);
      assert(powerManager.checkedReads == 0);
      assert(powerManager.cache.battery_poll_ms == 1000 && powerManager.cache.battery_percent == 80);
    }
    powerManager.now = 2501;
    powerManager.percent = targetPercent;
    powerManager.gaugeOk = true;
    rust.display.pixels.fill(0xff);
    if (attempt) {
      assert(xp_app_test_committed_status(
          &facts, &value, [](XpEpubStatusFacts* f) { readFacts(f, XP_EPUB_STATUS_COMMIT); }, 255));
    } else {
      readFacts(&facts, XP_EPUB_STATUS_LIVE);
      assert(xp_app_test_reader_status(&facts, &value));
    }
    assert(facts.battery_percent == targetPercent && powerManager.checkedReads == 1);
    assert(powerManager.cache.battery_poll_ms == 2501);
    return rust.display.pixels;
  };
  if (!primary) {
    const auto reference = sampleFooter(false, true, 79);
    assert(sampleFooter(true, false, 79) == reference);
    assert(sampleFooter(true, true, 79) == reference);
    assert(sampleFooter(false, true, 80) != reference);
    const char* title =
        "A chapter with a long title that must truncate between the status clusters on a narrow display";
    value.title = {reinterpret_cast<const uint8_t*>(title), static_cast<uint32_t>(strlen(title))};
    value.bookmarked = 1;
    // All preparation allocations are fallible. The device callback is the admission boundary.
    s = {true, true, 1, true, true, 2, true, 0, 4, 0};
    readFacts(&facts, XP_EPUB_STATUS_PREPARE);
    auto commit = [](XpEpubStatusFacts* f) { readFacts(f, XP_EPUB_STATUS_COMMIT); };
    xp_test_fail_allocation_after(SIZE_MAX);
    assert(xp_app_test_committed_status(&facts, &value, commit, 255));
    const auto allocationCount = xp_test_allocation_attempts();
    assert(allocationCount > 3);
    for (size_t failure = 0; failure < allocationCount; ++failure) {
      powerManager.cache = {79, 1000};
      powerManager.now = 2501;
      readFacts(&facts, XP_EPUB_STATUS_PREPARE);
      const auto charges = gpio.samples, rtcCalls = halClock.samples, gaugeReads = powerManager.checkedReads;
      xp_test_fail_allocation_after(failure);
      assert(!xp_app_test_committed_status(&facts, &value, commit, 255));
      xp_test_fail_allocation_after(SIZE_MAX);
      assert(gpio.samples == charges && halClock.samples == rtcCalls && powerManager.checkedReads == gaugeReads);
      assert(powerManager.cache.battery_percent == 79 && powerManager.cache.battery_poll_ms == 1000);
    }
    if (argc > 1) {
      const char* fallback =
          "עברית العربية 한글 — A chapter with a long title that must fit between the clock and gauge";
      value.title = {reinterpret_cast<const uint8_t*>(fallback), static_cast<uint32_t>(strlen(fallback))};
    }
    for (int orientation = 0; orientation < 4; ++orientation) {
      rust.orient(orientation);
      for (bool twelve : {false, true})
        for (bool charging : {false, true})
          for (int clock : {1, 2}) {
            s = {true, true, 1, true, true, static_cast<uint8_t>(clock), twelve, 0, 4, 0};
            auto sequence = [&](bool committed) {
              powerManager.cache = {80, 1000};
              powerManager.checkedReads = 0;
              halClock.cache = {0, 0, true, false};
              halClock.reads = 0;
              halClock.sequenced = true;
              gpio.charging = charging;
              std::vector<std::array<uint8_t, HalDisplay::BUFFER_SIZE>> frames;
              for (uint32_t tick : {2499u, 2500u, 3999u, 4000u, 12498u, 12499u, 22499u}) {
                powerManager.now = tick;
                powerManager.gaugeOk = tick != 4000;
                powerManager.percent = tick >= 12499 ? 100 : 9;
                halClock.gaugeTick = tick;
                halClock.ok = tick != 22499;
                halClock.hour = tick >= 12499 ? 22 : 9;
                halClock.minute = tick >= 12499 ? 38 : 59;
                if (committed) {
                  auto before = powerManager.cache;
                  auto oldClock = halClock.cache;
                  const auto count = powerManager.checkedReads, reads = halClock.reads, charges = gpio.samples;
                  readFacts(&facts, XP_EPUB_STATUS_PREPARE);
                  assert(count == powerManager.checkedReads && reads == halClock.reads && charges == gpio.samples);
                  assert(before.battery_poll_ms == powerManager.cache.battery_poll_ms &&
                         oldClock.last_poll_ms == halClock.cache.last_poll_ms);
                  assert(xp_app_test_committed_status(
                      &facts, &value, [](XpEpubStatusFacts* f) { readFacts(f, XP_EPUB_STATUS_COMMIT); }, 0x69));
                } else {
                  readFacts(&facts, XP_EPUB_STATUS_LIVE);
                  rust.display.pixels.fill(0x69);
                  assert(xp_app_test_reader_status(&facts, &value));
                }
                frames.push_back(rust.display.pixels);
              }
              assert(powerManager.checkedReads == 4 && powerManager.cache.battery_poll_ms == 22499 &&
                     powerManager.cache.battery_percent == 100);
              assert(halClock.reads == 3 && halClock.cache.last_poll_ms == 22499 &&
                     halClock.cache.utc == 22 * 3600 + 38 * 60);
              return frames;
            };
            auto base = sequence(false);
            assert(sequence(true) == base);
            assert(base.front() != base[1] && base[4] != base[5]);
          }
    }
  }
  std::cout << test << " cases, " << comparisons << " exact framebuffer comparisons\n";
}
