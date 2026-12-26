// HDR1 parent 886f5c9b0. The two fragments contain the Library active/sleep and
// definition painters. Non-recording bitmap draws end at the same SDK target.
#include <Memory.h>
#include <xp_ui_reader_chrome.h>

#include <atomic>
#include <string>

#include "../ui_header/native_oracle/HeaderPaint.inc"
#include "components/icons/listIcons.h"
#include "components/icons/search32.h"

static HalDisplay headerPanel;
static GfxRenderer renderer(headerPanel);

namespace header_fixture {
struct XpLibraryHeader {
  XpUiReaderControl headerControls[3]{};
  uint8_t headerCount{};
  alignas(uintptr_t) unsigned char scratch[516 * sizeof(uintptr_t)];
};
struct DefinitionBandHeader {
  XpUiRect band;
  int16_t inset, strip, glyphWidth, glyphHeight, gap;
  uint8_t left, centered, percentage;
  bool clock, twelveHour;
  int32_t font;
};
struct XpDefinitionPayloadStorage {
  struct Slot {
    std::string headword;
  } slots[1];
};
struct DefinitionPayload {
  static const auto& get(const XpDefinitionPayloadStorage* value) { return *value; }
};
struct ThemeProxy {
  static constexpr auto applyHeaderStatus = BaseTheme::applyHeaderStatus;
} GUI;

static auto& sharedUiThemeCell() {
  static std::atomic<const fui::ThemeTokens*> cell{&fixtureHeaderTokens()};
  return cell;
}
static auto makeUiTarget(const GfxRenderer& gfx) {
  fui::GfxRendererTarget target(gfx, gpio.touch);
  const auto spec = uiScaleSpec();
  target.setFont(fui::GfxRendererTarget::FONT_SMALL, spec.smallFontId);
  target.setFont(fui::GfxRendererTarget::FONT_BODY, spec.bodyFontId);
  target.setFont(fui::GfxRendererTarget::FONT_TITLE, spec.titleFontId);
  target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  return target;
}
static void paintUiHeader(fui::Frame<24>& frame, fui::Rect rect, const fui::HeaderProps& props) {
  fui::header(frame, rect, props);
}
struct RecordingUiTarget {
  fui::GfxRendererTarget& target;
  RecordingUiTarget(fui::GfxRendererTarget& native, const GfxRenderer&) : target(native) {}
  operator fui::DrawTarget&() const { return target; }
};
#include "../ui_header/native_oracle/Definition.inc"
#include "../ui_header/native_oracle/Library.inc"

static uint64_t fingerprint(const XpLibraryHeader& hits) {
  uint64_t value = 14695981039346656037ULL;
  const auto add = [&](uint32_t v) { value = (value ^ v) * 1099511628211ULL; };
  for (size_t i = 0; i < headerPanel.getBufferSize(); ++i) add(headerPanel.pixels[i]);
  add(hits.headerCount);
  for (uint8_t i = 0; i < hits.headerCount; ++i) {
    const auto& c = hits.headerControls[i];
    for (int x : {int(c.rect.x), int(c.rect.y), int(c.rect.w), int(c.rect.h), int(c.value), int(c.action)}) add(x);
  }
  return value;
}

static bool compareRust;
static void run(TextProfile profile) {
  assert((profile.width == 792 && profile.height == 528) || (profile.width == 800 && profile.height == 480));
  headerPanel.profileWidth = profile.width;
  headerPanel.profileHeight = profile.height;
  BoardConfig::ACTIVE = {{profile.top, profile.right, profile.bottom, profile.left},
                         profile.headerOffset,
                         profile.radius,
                         profile.bottomRadius,
                         profile.statusOffset};
  gpio.touch = profile.touch;
  renderer.begin();
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  int kind = -1;
  for (auto* m :
       {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values, &RoundedRaffMetrics::values}) {
    ++kind;
    UITheme::metrics = m;
    auto& tokens = fixtureHeaderTokens();
    tokens = fui::themeTokensForLineHeight(renderer.getLineHeight(UI_12_FONT_ID));
    tokens.headerHeight = m->headerHeight;
    tokens.headerSidePadding = m->headerSidePadding;
    tokens.headerUnderline = m->headerUnderlineSize;
    tokens.headerTitleAlign = static_cast<fui::TextAlign>(m->headerTitleAlign);
    for (int orientation = 0; orientation < 4; ++orientation) {
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
      const auto width = int16_t(renderer.getScreenWidth());
      const XpUiRect clip{0, 0, width, int16_t(renderer.getScreenHeight())};
      renderer.setClipRect(0, 0, clip.w, clip.h);
      XpUiCommand c{};
      c.rect = {0, int16_t(m->topPadding), width, int16_t(m->headerHeight)};
      for (bool inverted : {false, true}) {
        headerPanel.inverted = inverted;
        for (int mask = 7; mask >= 0; --mask) {
          c.style = mask;
          const HeaderSample sample{uint16_t(mask * 13), bool(mask & 1), "12:35"};
          const char* title =
              mask & 2 ? "Library" : "A long library search query with accents é and עברית repeated until it clips";
          XpLibraryHeader active{};
          headerPanel.pixels.fill(0x69);
          assert(xp_native_library_header(&c, &clip, title, &sample, &active, true));
          unsigned hits = 0;
          if (mask & 1) assert(active.headerControls[hits++].action == 6);
          if (mask & 2) {
            assert(active.headerControls[hits++].action == 4);
            if (mask & 4) assert(active.headerControls[hits++].action == 5);
          }
          assert(hits == active.headerCount);
          const auto ink = headerPanel.pixels;
          const auto result = fingerprint(active);
          std::printf("active %016llx\n", (unsigned long long)result);
          headerPanel.pixels[0] ^= 1;
          assert(fingerprint(active) != result);
          if (active.headerCount > 1) {
            std::swap(active.headerControls[0], active.headerControls[1]);
            assert(fingerprint(active) != result);
          }
          XpLibraryHeader none{};
          headerPanel.pixels.fill(0x69);
          assert(xp_native_library_header(&c, &clip, title, &sample, nullptr, false));
          assert(ink == headerPanel.pixels);
          std::printf("sleep %016llx\n", (unsigned long long)fingerprint(none));
          headerPanel.pixels.fill(0x69);
          assert(xp_native_library_header(&c, &clip, title, &sample, &none, false));
          assert(ink == headerPanel.pixels && none.headerCount == 0);
          if (compareRust) {
            for (bool publish : {true, false}) {
              headerPanel.pixels.fill(0x69);
              XpLibraryHeader actual{};
              auto target = makeUiTarget(renderer);
              replayHeader(renderer, target, kind, c.rect, clip, sample, title, nullptr, mask & 2, mask, publish,
                           [&](int id, XpUiRect area) {
                             assert(actual.headerCount < 3);
                             auto& slot = actual.headerControls[actual.headerCount++];
                             slot.rect = area;
                             slot.action = id;
                           });
              auto wanted = publish ? result : fingerprint(none);
              if (ink != headerPanel.pixels || (publish && fingerprint(actual) != wanted) ||
                  (!publish && actual.headerCount)) {
                fprintf(stderr,
                        "Library mismatch kind %d orientation %d mask %d active %d pixels %d hits %d byte %td\n", kind,
                        orientation, mask, publish, ink == headerPanel.pixels, actual.headerCount,
                        std::mismatch(ink.begin(), ink.end(), headerPanel.pixels.begin()).first - ink.begin());
                for (int i = 0; i < actual.headerCount; i++)
                  for (auto* owner : {&actual, &active}) {
                    auto r = owner->headerControls[i].rect;
                    fprintf(stderr, " %d %d %d %d %d\n", owner->headerControls[i].action, r.x, r.y, r.w, r.h);
                  }
                std::abort();
              }
            }
          }
        }
        for (int pages : {1, 18}) {
          XpDefinitionPayloadStorage payload{};
          payload.slots[0].headword =
              pages == 1 ? "lookup" : "Long definition title, combining é and עברית with a counter that clips";
          DefinitionBand frame;
          DefinitionBandHeader style{};
          assert(xp_native_definition_band_prepare(&frame, &payload, c.rect, pages - 1, pages, &style));
          headerPanel.pixels.fill(0x69);
          xp_native_definition_band_title(&frame);
          XpLibraryHeader none{};
          std::printf("title %016llx\n", (unsigned long long)fingerprint(none));
          if (compareRust) {
            const auto ink = headerPanel.pixels;
            headerPanel.pixels.fill(0x69);
            auto target = makeUiTarget(renderer);
            replayHeader(renderer, target, kind, c.rect, clip, HeaderSample{}, payload.slots[0].headword.c_str(),
                         pages > 1 ? frame.counter : nullptr, false, -3, false, [](int, XpUiRect) { std::abort(); });
            assert(ink == headerPanel.pixels);
          }
          for (int background : {0, 255}) {
            for (bool charging : {false, true}) {
              for (int level : {0, 10, 11, 40, 41, 70, 71, 99, 100}) {
                headerPanel.pixels.fill(background);
                const auto x = style.band.x + style.band.w - style.inset - style.glyphWidth - 2;
                xp_native_definition_band_battery(&frame, x, level, charging);
                std::printf("battery %016llx\n", (unsigned long long)fingerprint(none));
                if (compareRust) {
                  const auto ink = headerPanel.pixels;
                  headerPanel.pixels.fill(background);
                  printf("sample %d %d\n", level, charging);
                  fflush(stdout);
                  for (;;) {
                    int brush, left, top, w, h;
                    assert(scanf("%d", &brush) == 1);
                    if (!brush) break;
                    assert(scanf("%d%d%d%d", &left, &top, &w, &h) == 4);
                    renderer.fillRect(left, top, w, h, brush == 1);
                  }
                  assert(ink == headerPanel.pixels);
                }
              }
            }
          }
        }
      }
    }
  }
}
}  // namespace header_fixture
