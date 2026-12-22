#include "ChromeFixture.h"

#include <BoardConfig.h>
#include <FreeInkUIIcon.h>
#include <Memory.h>
#include <PreparedGfxTarget.h>
#include <xp_hal.h>
#include <xp_simple_screen.h>
#include <xp_ui_boot.h>
#include <xp_ui_network.h>
#include <xp_ui_reader_chrome.h>

#include <bitset>
#include <cassert>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <vector>

#include "../ui_runtime/app_leaves.h"
#include "BandComparison.h"
#include "OwnerReference.h"
#include "ScreenHeap.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UIScale.h"
#include "components/icons/headerIcons.h"

namespace fui = freeink::ui;
#include "HeaderFixtureHardware.h"
#include "LegacyChrome.inc"
#include "clock_methods.inc"

void paintRemapHint(GfxRenderer& renderer, const XpUiCommand& c) {
  const Rect rect{c.rect.x, c.rect.y, c.rect.w, c.rect.h};
  if (c.resource == 0x80000004u) {
    drawSubHeader(renderer, rect, "Press a front button", nullptr);
  } else {
    drawHelpText(renderer, rect, c.resource == 0x80000005u ? "Already assigned" : "Hold to reset");
  }
}

namespace presentation_fixture {
struct MappedInputManager {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  bool swapPairs = false;
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) const {
    return swapPairs ? Labels{b, a, d, c} : Labels{a, b, c, d};
  }
};
struct BaseTheme {
  int homeThemeKind() const { return 0; }
  void drawButtonHints(GfxRenderer& r, const char* a, const char* b, const char* c, const char* d) const {
    drawBaseHints(r, a, b, c, d);
  }
};
const BaseTheme theme;
struct PreparedStatusPreview {
  std::function<void(GfxRenderer&)> paint = makePreviewPainter();
};
#define GUI theme
#include "LiveOwners.inc"
#undef GUI
}  // namespace presentation_fixture

void compareChromeBands(GfxRenderer& renderer, HalDisplay& display, const XpUiScene& scene, const XpUiPaint& body,
                        uint32_t header, uint32_t footer, const char* title, bool crash, int kind,
                        const XpUiSettingsResources* rows, const char* const* footerLabels) {
  using namespace presentation_fixture;
  const auto original = display.pixels;
  const bool polarity = display.inverted;
  for (bool inverted : {false, true}) {
    display.inverted = inverted;
    {
      const bool keyboard = header == 1;
      MappedInputManager::Labels hints{"« Back", crash ? "" : "Select",
                                       crash      ? ""
                                       : keyboard ? "Left"
                                                  : "Up",
                                       crash      ? ""
                                       : keyboard ? "Right"
                                                  : "Down"};
      if (footerLabels) hints = {footerLabels[0], footerLabels[1], footerLabels[2], footerLabels[3]};
      struct Legacy {
        GfxRenderer& renderer;
        const XpUiPaint& body;
        uint32_t header, footer;
        const char* title;
        MappedInputManager::Labels labels;
        bool crash;
        const char* trailing;
      } legacy{renderer, body,  header, footer,
               title,    hints, crash,  kind == XP_UI_SETTINGS_ROOT ? fixtureVersion : nullptr};
      const XpUiPaint old{&legacy, nullptr, nullptr,
                          [](void* p, uint32_t id, uint32_t generation) -> uint8_t {
                            const auto& source = static_cast<Legacy*>(p)->body;
                            return source.resource_valid && source.resource_valid(source.context, id, generation);
                          },
                          [](void* p, const XpGlyphTarget* target, const XpUiCommand* command, XpUiRect clip) {
                            const auto& old = *static_cast<Legacy*>(p);
                            auto& r = old.renderer;
                            const auto id = command->resource;
                            const auto saved = r.getClipRect();
                            if (old.crash || (id == old.footer && old.header == UINT32_MAX)) {
                              if (id == 1001) clip = legacyFooterClip(r, clip);
                              r.setClipRect(clip.x, clip.y, clip.w, clip.h);
                            }
                            if (id == old.header) {
                              const auto rect = command->rect;
                              legacyDrawHeader(r, Rect{rect.x, rect.y, rect.w, rect.h}, old.title, old.trailing,
                                               !old.crash);
                            } else if (id == old.footer) {
                              const auto& l = old.labels;
                              legacyDrawButtonHints(r, l.btn1, l.btn2, l.btn3, l.btn4);
                            } else if (id == 0x80000003u && old.header == 0x80000001u) {
                              paintLegacyPreview(r);
                            } else {
                              old.body.resource(old.body.context, target, command, clip);
                            }
                            r.setClipRect(saved[0], saved[1], saved[2], saved[3]);
                          }};
      halClock.reset();
      assert(renderer.drawUiScene(scene, &old));
      const auto expected = display.pixels;
      display.pixels.fill(0x5a);
      mappedInputManager.swapPairs = keyboard && footerLabels;
      runOwner(renderer, display, scene, old, header, footer, title, hints, crash, kind, rows, expected);
      mappedInputManager.swapPairs = false;
      if (crash || kind > XP_UI_SETTINGS_ROOT) {
        recordOwnerReference(crash ? "Crash" : title, renderer.getOrientation(), inverted, expected);
      }
      // Also repaint independent rows out of order, with sentinels on both ends.
      SimpleScreenPresentation frame(
          renderer, scene, body, header, footer,
          {&hints, [](const void* owner) { return *static_cast<const MappedInputManager::Labels*>(owner); }});
      if (crash) frame.useSceneChromeClip();
      if (header == UINT32_MAX && footer == 1001) frame.setPortraitFooterClip();
      halClock.reset();
      injected = comparisons = equalBands = completed = errors = 0;
      assert(frame.prepareHeader(title, legacy.trailing, !crash));
      assert(!frame.prepareBands());
      assert(frame.paintBuffered());
      require(display.pixels == expected, "arbitrary-band base pixels");
      assert(frame.prepareBands());
      const auto clocks = halClock.samples, batteries = powerManager.samples, charges = gpio.samples;
      comparePhysicalRows(renderer, display, [&](const XpGlyphTarget& target) { return frame.paintBand(target); });
      assert(!frame.paintBand({}));
      assert(clocks == halClock.samples && batteries == powerManager.samples && charges == gpio.samples);
    }
  }
  display.pixels = original;
  display.inverted = polarity;
}

void setOwnerTestRenderer(GfxRenderer& renderer) { presentation_fixture::fixtureRenderer = &renderer; }

#ifdef APP_OWNER_PIXELS
#include "../panel_reference/BandPaint.h"
#include "OwnerFixture.h"
#include "components/ListBandPresentation.h"
#include "util/QrUtils.h"

HalDisplay display;
static bool freezingReleaseResources;
#define GUI presentation_fixture::theme
#include "screen_header.inc"
#undef GUI

namespace release_fixture {
using presentation_fixture::fixtureRenderer;
using presentation_fixture::STR_FILE_TRANSFER;
using presentation_fixture::STR_SETTINGS_TITLE;
using presentation_fixture::tr;
constexpr const char* STR_WIFI_NETWORKS = "Wi-Fi Networks";
constexpr const char* STR_DISPLAY_QR = "Display QR";
#pragma push_macro("LOG_INF")
#undef LOG_INF
#define LOG_INF(...) ((void)0)
#define CROSSPOINT_VERSION "1.2.3"
#include "release_simple.inc"
#undef CROSSPOINT_VERSION
#pragma pop_macro("LOG_INF")
}  // namespace release_fixture

uint8_t paintReleaseOwner(unsigned screen, const XpUiScene* scene, const XpUiPaint* resources, bool guard) {
  using presentation_fixture::fixtureRenderer;
  auto& r = *fixtureRenderer;
  // A reference draw would prewarm the SD face before the scan.
  if (!guard && !r.drawUiScene(*scene, resources)) return 0;
  const auto reference = display.pixels;
  display.controller = HalDisplay::Controller::UC8253;
  halClock.reset();
  display.pixels.fill(0xa7);
  const auto prior = display.pixels;
  const auto kind = XpSimpleScreen(screen);
  const char* title = kind == XP_SIMPLE_KEYBOARD ? "Keyboard" : nullptr;
  freezingReleaseResources = true;
  auto* owner = static_cast<release_fixture::SimpleBands*>(
      release_fixture::xp_native_simple_band_prepare(kind, title, 0, scene, resources, nullptr));
  freezingReleaseResources = false;
  assert(owner && display.source && display.pixels == prior);
  if (!guard)
    checkBandPaint(reference, display.DISPLAY_HEIGHT, display.DISPLAY_WIDTH_BYTES, 0x93,
                   [&](uint8_t* dest, int start, int rows) {
                     screenHeap::beginBand();
                     assert(owner->frame.paintRows(dest, start, rows));
                     screenHeap::endBand();
                   });
  release_fixture::xp_native_simple_band_release(owner);
  assert(!display.source);
  display.controller = HalDisplay::Controller::Other;
  display.pixels = reference;
  return 1;
}
void paintOwnerBaseHeader(GfxRenderer& renderer, const XpUiCommand& c, const char* title, const char* trailing) {
  legacyDrawHeader(renderer, Rect{c.rect.x, c.rect.y, c.rect.w, c.rect.h}, title, trailing, true);
}
void paintOwnerBaseHints(GfxRenderer& renderer, const char* a, const char* b, const char* c, const char* d,
                         const XpUiRect* clip) {
  const auto saved = renderer.getClipRect();
  if (clip) {
    const auto rotated = legacyFooterClip(renderer, *clip);
    renderer.setClipRect(rotated.x, rotated.y, rotated.w, rotated.h);
  }
  if (freezingReleaseResources)
    drawBaseHints(renderer, a, b, c, d);
  else
    legacyDrawButtonHints(renderer, a, b, c, d);
  renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
}
void checkOwnerRestored() { presentation_fixture::checkRestored(); }
uint8_t paintAppFallback(const XpUiScene* s, const XpUiPaint* p) { return presentation_fixture::paintFallback(s, p); }
static size_t beforePublication;
void checkAppPublicationBeforeRefresh() {
  presentation_fixture::require(xp_test_scene_publications() == beforePublication + 1, "publication before refresh");
}
void runReleaseOwner(GfxRenderer& r, const std::function<void()>& render) {
  using namespace presentation_fixture;
  fixtureRenderer = &r;
  fixtureDisplay = &display;
  for (int orientation = 0; orientation < 4; ++orientation) {
    r.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    r.setClipRect(0, 0, r.getScreenWidth(), r.getScreenHeight());
    for (bool inverted : {false, true}) {
      display.inverted = inverted;
      display.controller = HalDisplay::Controller::Other;
      display.pixels.fill(0x39);
      halClock.reset();
      beforePublication = xp_test_scene_publications();
      const auto refreshes = display.refreshes;
      render();
      assert(display.refreshes == refreshes + 1);
    }
  }
}
void runAppPixelMatrix(GfxRenderer& renderer, HalDisplay& display, const char* screen, bool hasHeader,
                       const std::function<void()>& render) {
  using namespace presentation_fixture;
  fixtureRenderer = &renderer;
  fixtureDisplay = &display;
  for (int orientation = 0; orientation < 4; ++orientation)
    for (bool inverted : {false, true}) {
      display.inverted = inverted;
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
      renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
      display.expectedAtRefresh = nullptr;
      display.controller = HalDisplay::Controller::Other;
      fault = Fault::Presentation;
      injected = comparisons = completed = 0;
      halClock.reset();
      display.pixels.fill(0x5a);
      auto before = display.refreshes;
      beforePublication = xp_test_scene_publications();
      render();
      require(display.refreshes == before + 1, "base refresh");
      require(injected == 0 && comparisons == 0 && completed == 0, "other controller declines before capture");
      const auto expected = display.pixels;
      display.expectedAtRefresh = expected.data();
      display.controller = HalDisplay::Controller::UC8253;
      auto paint = [&](Fault f) {
        fault = f;
        injected = comparisons = equalBands = completed = errors = 0;
        halClock.reset();
        display.pixels.fill(0x69);
        before = display.refreshes;
        beforePublication = xp_test_scene_publications();
        if (f == Fault::Fonts) {
          assert(xp_font_screen_begin(renderer.getFontMap().raw()));
          heldFontCapture = true;
          ++injected;
        }
        const bool accepted = f != Fault::Buffered && f != Fault::FallbackRejected;
        render();
        if (f == Fault::Text) injected += screenHeap::injected();
        require(xp_test_scene_publications() == beforePublication + unsigned(accepted), "App publication count");
        require(injected == unsigned(f != Fault::None) + unsigned(f == Fault::FallbackRejected),
                "App injection reached");
        require(display.refreshes == before + unsigned(accepted), "App refresh count");
        if (accepted) require(display.pixels == expected, "App legacy bytes");
        require(
            comparisons == ((f == Fault::None || f == Fault::LastMismatch) ? 32 : unsigned(f == Fault::FirstMismatch)),
            "App comparison count");
        require(equalBands == comparisons - unsigned(f == Fault::LastMismatch || f == Fault::FirstMismatch),
                "App matching bands");
        require(completed == unsigned(f == Fault::None), "App completed frame");
        require(errors == unsigned(f == Fault::Text || f == Fault::Scratch || f == Fault::LastMismatch ||
                                   f == Fault::Band || f == Fault::FirstMismatch || f == Fault::Fonts),
                "App failure log");
        checkRestored();
      };
      paint(Fault::None);
      recordOwnerReference(screen, orientation, inverted, expected);
      if (orientation == 0 && !inverted) {
        const auto requests = screenHeap::preparationRequests();
        require(requests > 0, "App text prepared");
        for (size_t i = 0; i < requests; ++i) {
          screenHeap::failAfter(i);
          paint(Fault::Text);
        }
        screenHeap::failAfter(SIZE_MAX);
        for (auto f : {Fault::Presentation, Fault::Header, Fault::Scratch, Fault::Fonts, Fault::Buffered,
                       Fault::FallbackRejected, Fault::Band, Fault::FirstMismatch, Fault::LastMismatch}) {
          if (f == Fault::Header && !hasHeader) continue;
          paint(f);
          paint(Fault::None);
        }
      }
    }
  display.expectedAtRefresh = nullptr;
}
void runAppOverlay(GfxRenderer& renderer, HalDisplay& display, const std::function<void()>& render) {
  using namespace presentation_fixture;
  fixtureRenderer = &renderer;
  fixtureDisplay = &display;
  fault = Fault::Presentation;
  for (int orientation = 0; orientation < 4; ++orientation)
    for (bool inverted : {false, true}) {
      display.inverted = inverted;
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
      renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
      auto draw = [&](HalDisplay::Controller controller) {
        display.controller = controller;
        display.pixels.fill(0x69);
        auto before = display.refreshes;
        beforePublication = xp_test_scene_publications();
        render();
        require(display.refreshes == before + 1 && injected == 0 && comparisons == 0,
                "overlay declines before allocation");
        checkRestored();
      };
      draw(HalDisplay::Controller::Other);
      const auto expected = display.pixels;
      draw(HalDisplay::Controller::UC8253);
      require(display.pixels == expected && std::count(expected.begin(), expected.end(), uint8_t(0x69)) > 0,
              "overlay parent pixels");
    }
}
#endif
