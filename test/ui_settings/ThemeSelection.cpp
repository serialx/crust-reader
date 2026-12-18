// Host allocation and device leaves for UITheme. No renderer is needed for selection.
#include <Memory.h>

#include <cassert>
#include <cstdio>

struct ThemeAllocation {
  static inline bool deny;
  static inline int requests, live;

  static void* operator new(size_t size) {
    ++requests;
    if (deny) throw std::bad_alloc();
    ++live;
    return ::operator new(size);
  }
  static void* operator new(size_t size, const std::nothrow_t&) noexcept {
    if (!deny) return operator new(size);
    ++requests;
    return nullptr;
  }
  static void operator delete(void* p) {
    --live;
    ::operator delete(p);
  }
};

#include "UITheme.h"
#include "components/themes/lyra/Lyra3CoversTheme.h"
#include "components/themes/roundedraff/RoundedRaffTheme.h"

static bool hidden;
static int errors;
struct HalMemory {
  int totalBytes;
  static inline int psram;
  static HalMemory getPsramHeap() { return {psram}; }
};
struct RenderLock {
  static inline UITheme* writer;
  RenderLock() { assert(writer->themeChangePending()); }
};

#define LOG_DBG(...) ((void)0)
#define LOG_ERR(...) (++errors)
#include "writer.inc"

bool BaseTheme::buttonHintsHidden() { return hidden; }
void BaseTheme::fillBatteryIcon(const GfxRenderer&, Rect, uint16_t) const {}
void LyraTheme::fillBatteryIcon(const GfxRenderer&, Rect, uint16_t) const {}
void BaseTheme::drawButtonHints(GfxRenderer&, const char*, const char*, const char*, const char*) const {}
void LyraTheme::drawButtonHints(GfxRenderer&, const char*, const char*, const char*, const char*) const {}
void RoundedRaffTheme::drawButtonHints(GfxRenderer&, const char*, const char*, const char*, const char*) const {}
void BaseTheme::drawSideButtonHints(const GfxRenderer&, const char*, const char*) const {}
void LyraTheme::drawSideButtonHints(const GfxRenderer&, const char*, const char*) const {}
void BaseTheme::drawHeader(const GfxRenderer&, Rect, const char*, const char*, bool) const {}
void BaseTheme::drawSubHeader(const GfxRenderer&, Rect, const char*, const char*) const {}
void LyraTheme::drawSubHeader(const GfxRenderer&, Rect, const char*, const char*) const {}
Rect BaseTheme::drawPopup(const GfxRenderer&, const char*) const { return Rect{}; }
void BaseTheme::fillPopupProgress(const GfxRenderer&, const Rect&, int) const {}
void BaseTheme::drawTextField(const GfxRenderer&, Rect, int, bool, int, int) const {}
void RoundedRaffTheme::drawTextField(const GfxRenderer&, Rect, int, bool, int, int) const {}

static void check(int before, int requested, bool hot, bool deny) {
  SETTINGS.uiTheme = before;
  UITheme ui;
  RenderLock::writer = &ui;
  hidden = false;
  ui.getMetrics();
  assert(ui.metricsValid);
  SETTINGS.uiTheme = requested;
  ThemeAllocation::requests = errors = 0;
  ThemeAllocation::deny = deny;
  bool threw = false;
  try {
    if (hot)
      ui.changeTheme(static_cast<CrossPointSettings::UI_THEME>(requested));
    else
      ui.reload();
  } catch (const std::bad_alloc&) {
    // A throwing allocation is fatal on firmware. Observe the boundary on the host.
    threw = true;
  }
  ThemeAllocation::deny = false;
  assert(SETTINGS.uiTheme == requested && ThemeAllocation::live == 1);
  if (!threw) assert(!ui.themeChangePending());
  const bool valid = ui.metricsValid;
  const auto& m = ui.getMetrics();
  const auto& t = ui.getTheme();
  const int hints = m.buttonHintsHeight;
  hidden = true;
  assert(ui.getMetrics().buttonHintsHeight == 0);
  hidden = false;
  assert(ui.getMetrics().buttonHintsHeight == hints);
  std::printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n", before, requested, hot, deny,
              HalMemory::psram, ThemeAllocation::requests, threw, errors, valid, UITheme::hasCoverGridHome(),
              t.homeThemeKind(), t.showsFileIcons(), t.batteryFillStyle(), m.homeCoverTileHeight, m.listRowHeight,
              m.headerTitleAlign, m.headerClockCentered, m.tabBarHeight, hints, m.popupCornerRadius,
              m.popupProgressDrawOutline, m.textFieldNormalThickness);
}

int main() {
  // Initial Lyra denial has no previously installed object to retain.
  SETTINGS.uiTheme = CrossPointSettings::LYRA;
  ThemeAllocation::deny = true;
  {
    UITheme fallback;
    assert(!fallback.currentTheme && fallback.getTheme().homeThemeKind() == 0);
    assert(fallback.getMetrics().listRowHeight == BaseMetrics::values.listRowHeight);
  }
  ThemeAllocation::deny = false;
  for (int psram : {0, 1}) {
    HalMemory::psram = psram;
    for (int before = 0; before <= 4; ++before)
      // Value 5 has no case in setTheme but is representable by UI_THEME.
      for (int requested = 0; requested <= 5; ++requested)
        for (bool hot : {false, true}) {
          check(before, requested, hot, false);
          check(before, requested, hot, true);
        }
  }
}
