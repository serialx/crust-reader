#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <fontIds.h>
#include <xp_ui.h>

#include "BandComparison.h"
#include "OwnerFonts.h"
#include "OwnerReference.h"
#include "ScreenHeap.h"
#include "SplashFaults.h"
#include "Trace.h"
#include "components/BootSplashPresentation.h"
#include "images/Logo120.h"

static uint8_t buildSplash(const XpUiBootLayout* layout, const XpUiBootMetrics* metrics, const XpUiBuffer* arena,
                           XpUiScene* scene) {
  auto available = *arena;
  if (splashFault == SplashFault::SceneBuild) {
    ++splashInjected;
    available.command_capacity = 1;
  }
  return xp_ui_boot_view(layout, metrics, &available, scene);
}
#define xp_ui_boot_view buildSplash
#include "components/BootSplashPresentation.cpp"
#undef xp_ui_boot_view

void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

#include "SplashOwnerFixture.h"

int main() {
  HalDisplay display;
  GfxRenderer renderer(display);
  renderer.begin();
  const auto faces = ownerFonts();
  static EpdFont regular(faces.small), bold(faces.smallBold);
  for (int id : {UI_10_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  for (int orientation = 0; orientation < 4; ++orientation) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
    for (bool inverted : {false, true}) {
      display.inverted = inverted;
      const int width = renderer.getScreenWidth(), height = renderer.getScreenHeight();
      renderer.clearScreen();
      renderer.drawImage(Logo120, (width - 120) / 2, (height - 120) / 2, 120, 120);
      renderer.drawCenteredText(UI_10_FONT_ID, height / 2 + 70, "Crust Reader", true, EpdFontFamily::BOLD);
      renderer.drawCenteredText(SMALL_FONT_ID, height / 2 + 95, "Booting…");
      renderer.drawCenteredText(SMALL_FONT_ID, height - 30, "1.2.3");
      const auto expected = display.pixels;
      display.expectedAtRefresh = expected.data();
      splashReference = display.getFrameBuffer();
      splashHeight = display.getDisplayHeight();
      splashStride = display.getDisplayWidthBytes();
      BootActivity owner{{}, renderer, display};
      auto update = [&](SplashFault f) {
        splashFault = f;
        splashInjected = splashCompared = splashMatched = 0;
        const auto before = display.refreshes;
        const auto published = owner.publishes, rejected = owner.rejections;
        display.pixels.fill(0x69);
        if (f == SplashFault::Fonts) {
          assert(xp_font_screen_begin(renderer.getFontMap().raw()));
          ++splashInjected;
        }
        owner.onEnter();
        screenHeap::requireReleased();
        const bool accepted = f != SplashFault::Buffered && f != SplashFault::SceneBuild;
        assert(display.refreshes == before + accepted && owner.publishes == published + accepted &&
               owner.rejections == rejected + !accepted);
        assert(owner.publication.ready == accepted && bool(owner.gate.failed) == !accepted && !splashScratchLive);
        if (accepted) assert(display.pixels == expected);
        if (f == SplashFault::Text) splashInjected += screenHeap::injected();
        assert(splashInjected == unsigned(f != SplashFault::None));
        assert(splashCompared == ((f == SplashFault::None || f == SplashFault::LastMismatch) ? 32 : 0));
        assert(splashMatched == splashCompared - unsigned(f == SplashFault::LastMismatch));
        XpPageTarget page{};
        renderer.pageTarget(page);
        assert(!page.glyphs.strip && page.glyphs.buffer == display.getFrameBuffer());
        assert(xp_font_screen_begin(renderer.getFontMap().raw()) && xp_font_screen_end(renderer.getFontMap().raw()));
      };
      update(SplashFault::None);
      if (!orientation && !inverted) {
        const auto requests = screenHeap::preparationRequests();
        std::printf("Prepared splash requests=%zu bytes=%zu\n", requests, screenHeap::heldBytes());
        assert(requests > 0);
        for (size_t i = 0; i < requests; ++i) {
          screenHeap::failAfter(i);
          update(SplashFault::Text);
        }
        screenHeap::failAfter(SIZE_MAX);
      }
      recordOwnerReference("Boot", orientation, inverted, expected);
      for (auto f : {SplashFault::SceneBuild, SplashFault::Scratch, SplashFault::Fonts, SplashFault::Buffered,
                     SplashFault::Band, SplashFault::LastMismatch}) {
        update(f);
        update(SplashFault::None);
      }
      BootSplashPresentation splash(renderer, "1.2.3", "Crust Reader", "Booting…");
      XpUiScene scene{};
      assert(splash.prepare(scene));
      const auto resources = splash.resources();
      compareSceneBands(renderer, display, scene, &resources);
      display.expectedAtRefresh = nullptr;
    }
  }
}
