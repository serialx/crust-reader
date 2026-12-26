// Real header and hint leaves with synthetic sensor, settings and wiring inputs.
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
#include "passive_metrics.inc"

static XpAppResources services;
extern "C" const XpAppResources* draw_services() { return &services; }
extern "C" bool draw_header(XpUiPlan*, XpUiRect, const char*, bool);

static void facts(GfxRenderer& r, HalDisplay& panel, const XpAppResources& app) {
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
      r.setClipRect(0, 0, clip.w, clip.h);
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
              for (bool directional : {false, true}) {
                std::array<uint8_t, 4> roles{};
                const char* expected[4];
                for (int i = 0; i < 4; ++i) {
                  auto role = order[i];
                  roles[role] = wiring[i];
                  if (role >= 2) {
                    if (o >= 2) role = 5 - role;
                    if (directional && o % 2) role += 2;
                  }
                  expected[i] = names[role];
                }
                SETTINGS = {roles[0], roles[1], roles[2], roles[3], 1};
                XpButtonHintFacts actual{};
                sampleButtonHints(&r, &actual);
                assert(actual.height == metrics.buttonHintsHeight);
                assert(!actual.prepared && !actual.replaying);
                if (!touch) {
                  assert(actual.theme == kind && actual.follow);
                  assert(std::equal(roles.begin(), roles.end(), actual.roles));
                  assert(std::equal(wiring.begin(), wiring.end(), actual.buttons));
                }
                panel.pixels.fill(0x69);
                native(r, expected[0], expected[1], expected[2], expected[3]);
                const auto ink = panel.pixels;
                panel.pixels.fill(0x69);
                XpPageTarget page{};
                r.pageTarget(page, false);
                xp_app_test_hints(&app, &page, &actual, labels, directional ? 6 : 4, nullptr, nullptr);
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
            xp_native_header_measure(&m, nullptr, nullptr, "63%", reading.clock, true, clip);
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
              for (bool fail : {true, false}) {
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
                const bool ready = draw_header(plan, {0, 0, clip.w, int16_t(metrics.headerHeight)},
                                               missing ? nullptr : "List", library);
                assert(ready == !fail);
                assert(halClock.samples == !skip && powerManager.samples == !skip && gpio.samples == !skip);
                assert(Clock::tick == 10999 + !skip);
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
  assert(rows == 6144);
}
}  // namespace draw
