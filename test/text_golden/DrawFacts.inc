// Real header and hint leaves with synthetic sensor, settings and wiring inputs.
#include "TextProfile.h"
#include "components/icons/listIcons.h"
#include "components/icons/search32.h"

namespace draw {
struct {
  uint8_t frontButtonBack, frontButtonConfirm, frontButtonLeft, frontButtonRight, frontButtonFollowOrientation;
  bool clockShowInHeader = true;
  uint8_t clockFormat = 0;
  decltype(::SETTINGS.hideBatteryPercentage) hideBatteryPercentage = ::SETTINGS.hideBatteryPercentage;
} SETTINGS;
struct MappedInputManager {
  static inline std::array<uint8_t, 4> physical;
  static auto frontButtonsInPhysicalOrder() { return physical; }
};
struct {
  uint8_t kind;
  uint8_t homeThemeKind() const { return kind; }
} GUI;
struct ListScope {
  GfxRenderer::RecordScope record;
  std::array<int, 4> clip;
};
static HalDisplay panel;
static GfxRenderer renderer(panel);
#include "draw_methods.inc"

// Keep the J5J target as a differential reference, including its glyph queries.
namespace j5j {
#define xp_native_header_measure reference_measure
#define xp_native_header_hit reference_hit
#define xp_native_header_actions reference_actions
#include "draw_inputs/header_j5j.txt"
#undef xp_native_header_actions
#undef xp_native_header_hit
#undef xp_native_header_measure
}  // namespace j5j
extern "C" void draw_measure(HeaderMeasures*, const char*, const char*, const char*, const char*, bool, XpUiRect);
extern "C" void draw_actions(XpUiRect, XpUiRect, XpUiRect, bool, bool);

static void headerTranscript() {
  auto& tokens = fixtureHeaderTokens();
  const auto saved = tokens;
  tokens.headerTitleAlign = fui::TextAlign::Left;
  tokens.headerHeight = 80;
  const XpUiRect clip{13, 7, 122, 47}, box{5, 6, 147, 54};
  const XpUiRect back{0, 2, 49, 45}, search{53, 1, 48, 48}, refresh{102, 3, 47, 47};
  for (auto title : {static_cast<const char*>(nullptr), "", "Mi", "Miשלום"}) {
    for (auto clock : {static_cast<const char*>(nullptr), "", "12:34"}) {
      for (bool hide : {false, true}) {
        SETTINGS.hideBatteryPercentage = hide ? CrossPointSettings::HIDE_BATTERY_PERCENTAGE::HIDE_ALWAYS
                                              : CrossPointSettings::HIDE_BATTERY_PERCENTAGE::SHOW;
        j5j::HeaderMeasures before{};
        HeaderMeasures after{};
        before.rect = after.rect = box;
        renderer.setClipRect(3, 4, 138, 61);
        const auto old = renderer.getClipRect();
        j5j::reference_measure(&before, title, "12/19", "63%", clock, false, clip);
        const auto measured = renderer.getClipRect();
        renderer.setClipRect(3, 4, 138, 61);
        draw_measure(&after, title, "12/19", "63%", clock, false, clip);
        static_assert(sizeof(before) == sizeof(after));
        assert(!memcmp(&before, &after, offsetof(HeaderMeasures, twelveHour) + sizeof(bool)));
        assert(renderer.getClipRect() == measured && (measured == old) == !clock);
      }
    }
  }
  SETTINGS.hideBatteryPercentage = CrossPointSettings::HIDE_BATTERY_PERCENTAGE::SHOW;
  tokens = saved;
  panel.pixels.fill(0x69);
  j5j::reference_actions(back, search, refresh, false, false);
  const auto pixels = panel.pixels;
  panel.pixels.fill(0x69);
  HeaderBackTapTarget::clear();
  draw_actions(back, search, refresh, false, false);
  assert(HeaderBackTapTarget::w == back.w && pixels == panel.pixels);
  draw_actions({}, {}, {}, false, false);
  assert(!HeaderBackTapTarget::w);
}

static XpAppResources services;
extern "C" const XpAppResources* draw_services() { return &services; }
extern "C" bool draw_header(XpUiPlan*, XpUiRect, const char*, bool, bool, bool, XpUiRect*);

static void checkTextSafeRect(TextProfile p) {
  HalDisplay screen;
  screen.profileWidth = p.width;
  screen.profileHeight = p.height;
  const auto active = BoardConfig::ACTIVE;
  const auto touch = gpio.touch;
  gpio.touch = p.touch;
  BoardConfig::ACTIVE.viewableInsets = {p.top, p.right, p.bottom, p.left};
  GfxRenderer gfx(screen);
  gfx.begin();
  for (int o = 0; o < 4; ++o) {
    gfx.setOrientation(static_cast<GfxRenderer::Orientation>(o));
    const auto old = makeUiTarget(gfx).deviceContext().safeRect();
    const auto safe = textSafeRect(gfx);
    assert(old.x == safe.x && old.y == safe.y && old.width == safe.width && old.height == safe.height);
  }
  BoardConfig::ACTIVE = active;
  gpio.touch = touch;
}

static void facts(GfxRenderer& r, HalDisplay& panel, const XpAppResources& app) {
  visitTextProfiles(checkTextSafeRect);
  services = app;
  target = &r;
  unsigned rows = 0;
  const char* names[] = {"Back", "OK", "Prev", "Next", "Up", "Down"};
  XpAppText labels[6]{};
  for (int i = 0; i < 6; ++i) labels[i] = {reinterpret_cast<const uint8_t*>(names[i]), strlen(names[i])};
  const ThemeMetrics* styles[] = {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values,
                                  &RoundedRaffMetrics::values};
  for (uint8_t kind : {0, 1, 2, 3}) {
    GUI.kind = kind;
    auto metrics = *styles[kind];
    UITheme::metrics = &metrics;
    const auto native = kind == 0   ? drawBaseHints
                        : kind == 3 ? RoundedRaffThemeDrawButtonHints
                                    : LyraThemeDrawButtonHints;
    for (int o = 0; o < 4; ++o) {
      r.setOrientation(static_cast<GfxRenderer::Orientation>(o));
      const XpUiRect clip{0, 0, int16_t(r.getScreenWidth()), int16_t(r.getScreenHeight())};
      headerTranscript();
      r.setClipRect(0, 0, clip.w, clip.h);
      if (kind == 3 && o == 0) {
        SETTINGS.clockShowInHeader = true;
        // An empty Home still records the indicators. Replay uses the same reading.
        halClock.reset();
        powerManager.samples = gpio.samples = 0;
        auto* home = xp_ui_plan_create(panel.profileWidth, panel.profileHeight, 24576);
        assert(home);
        XpUiRect unused[3]{};
        assert(draw_header(home, {0, 0, clip.w, int16_t(metrics.headerHeight)}, nullptr, false, false, true, unused));
        assert(halClock.samples == 1 && powerManager.samples == 1 && gpio.samples == 1);
        xp_ui_plan_drop(home);
      }
      for (bool inverted : {false, true})
        for (bool touch : {false, true}) {
          panel.inverted = inverted;
          gpio.touch = touch;
          metrics.buttonHintsHeight = touch ? 0 : 40;
          // The second board puts Confirm last. Give the hardware non-index IDs.
          for (auto wiring : {std::array<uint8_t, 4>{9, 5, 7, 3}, std::array<uint8_t, 4>{9, 7, 3, 5}}) {
            MappedInputManager::physical = wiring;
            uint8_t order[]{0, 1, 2, 3};
            do {
              for (uint8_t follow : {0, 1})
                for (int count : {1, 4, 6}) {
                  std::array<uint8_t, 4> roles{};
                  const char* expected[4];
                  for (int i = 0; i < 4; ++i) {
                    auto role = order[i];
                    roles[role] = wiring[i];
                    if (follow && role >= 2) {
                      if (o >= 2) role = 5 - role;
                      if (count == 6 && o % 2) role += 2;
                    }
                    // The one-label diagnostic can show Back only on the first button.
                    expected[i] = count == 1 && (i || role) ? "" : names[role];
                  }
                  SETTINGS = {roles[0], roles[1], roles[2], roles[3], follow};
                  XpButtonHintFacts actual{};
                  sampleButtonHints(&r, &actual);
                  assert(actual.height == metrics.buttonHintsHeight);
                  assert(!actual.prepared && !actual.replaying);
                  if (!touch) {
                    assert(actual.theme == kind && actual.follow == follow);
                    assert(std::equal(roles.begin(), roles.end(), actual.roles));
                    assert(std::equal(wiring.begin(), wiring.end(), actual.buttons));
                  }
                  panel.pixels.fill(0x69);
                  // Native hints draw in portrait. The scene supplies a logical clip to Rust.
                  r.setClipRect(0, 0, panel.profileHeight, panel.profileWidth);
                  native(r, expected[0], expected[1], expected[2], expected[3]);
                  r.setClipRect(0, 0, clip.w, clip.h);
                  const auto ink = panel.pixels;
                  panel.pixels.fill(0x69);
                  XpPageTarget page{};
                  r.pageTarget(page, false);
                  xp_app_test_hints(&app, &page, &actual, labels, count, nullptr, nullptr);
                  assert(ink == panel.pixels);
                  ++rows;
                }
            } while (std::next_permutation(order, order + 4));
          }
          // The first tick straddles a minute transition. Measurement must not resample.
          halClock.reset();
          powerManager.samples = gpio.samples = 0;
          for (bool clock : {true, false}) {
            SETTINGS.clockShowInHeader = clock;
            HeaderSample reading{};
            xp_native_list_status(&reading);
            assert(reading.percentage == 63 && reading.charging);
            assert(!strcmp(reading.clock, clock ? "12:34" : ""));
            HeaderMeasures m{};
            draw_measure(&m, nullptr, nullptr, "63%", reading.clock, true, clip);
            assert(m.screen.w == clip.w && m.screen.h == clip.h && m.orientation == o && m.touch == touch);
            assert(m.rect.h == metrics.headerHeight && !m.trailingWidth);
            assert(halClock.samples == 1 && Clock::tick == 11000);
            assert(gpio.samples == (clock ? 1 : 2) && gpio.samples == powerManager.samples);
          }
          // The action publishes Back before drawing. Even a rejected frame retains
          // this side effect. Library publishes its own controls instead.
          SETTINGS.clockShowInHeader = true;
          for (bool library : {true, false})
            for (bool missing : {true, false})
              for (bool supplied : {false, true}) {
                if (supplied && !library) continue;
                XpUiRect accepted[3]{};
                for (bool fail : {false, true}) {
                  HeaderBackTapTarget::set(1, 2, 3, 4);
                  halClock.reset();
                  powerManager.samples = gpio.samples = 0;
                  auto* plan = xp_ui_plan_create(panel.profileWidth, panel.profileHeight, fail ? 2048 : 24576);
                  assert(plan);
                  if (fail) {
                    uintptr_t storage[8];
                    xp_native_list_scope_begin(storage, plan, &clip);
                    for (int i = 0; i < 1000 && xp_ui_plan_ready(plan); ++i) r.drawPixel(i % 40, i / 40, i % 2);
                    xp_native_list_scope_end(storage);
                    assert(!xp_ui_plan_ready(plan));
                  }
                  const bool skip = missing && !library && kind == 3;
                  XpUiRect hits[3]{};
                  r.setClipRect(13, 2, 109, 38);
                  const auto prior = r.getClipRect();
                  const bool ready = draw_header(plan, {0, 0, clip.w, int16_t(metrics.headerHeight)},
                                                 missing ? nullptr : "List", library, supplied, false, hits);
                  assert(ready == !fail && prior == r.getClipRect() && !r.recordingPlan());
                  r.setClipRect(0, 0, clip.w, clip.h);
                  const unsigned reads = !skip && !supplied;
                  assert(halClock.samples == reads && powerManager.samples == reads && gpio.samples == reads);
                  assert(Clock::tick == 10999 + reads);
                  if (library) {
                    // Staged controls survive a refused plan. Only the list owner
                    // may publish them to the screen, never the global Back sink.
                    if (fail) {
                      assert(!memcmp(accepted, hits, sizeof(hits)));
                    } else {
                      std::copy_n(hits, 3, accepted);
                      assert(hits[0].w > 0);
                      if (supplied) {
                        assert(hits[1].w > 0 && hits[2].w > 0);
                        assert(hits[0].x < hits[2].x && hits[2].x < hits[1].x);
                      }
                    }
                  }
                  if (library || skip) {
                    assert(HeaderBackTapTarget::x == 1 && HeaderBackTapTarget::w == 3);
                  } else {
                    assert(HeaderBackTapTarget::w == (touch && !missing ? 48 : 0));
                  }
                  xp_ui_plan_drop(plan);
                }
              }
        }
    }
  }
  assert(rows == 18432);
}
}  // namespace draw
