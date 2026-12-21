#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIIcon.h>
#include <builtinFonts/all.h>
#include <xp_hal.h>

#include "BandComparison.h"
#include "ParentHeader.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UIScale.h"
#include "components/icons/headerIcons.h"

namespace fui = freeink::ui;
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

#include "HeaderFixtureHardware.h"

enum { ITEM_TIMEZONE, ITEM_DST, ITEM_FORMAT, ITEM_SHOW_ON_HOME, ITEM_SYNC };
namespace timezones {
struct Zone {
  const char* name;
};
const Zone* table() {
  static const Zone zones[] = {{"UTC"}};
  return zones;
}
int activeIndex() { return 0; }
}  // namespace timezones
constexpr const char* dstNames[]{"Auto", "On", "Off"};
struct {
  const char* get(const char* value) const { return value; }
} I18N;
#define tr(id) #id
struct ClockSettingsActivity {
  struct Row {
    const char* value = nullptr;
  } rowItems_[5];
  char syncTime_[9]{};
  void setCheckboxRow(Row&, bool) {}
  void prepareRows();
};
#include "clock_methods.inc"
#include "sync_row.inc"

int main() {
  HalDisplay display;
  GfxRenderer renderer(display);
  renderer.begin();
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  for (int orientation = 0; orientation < 4; ++orientation) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
    const Rect rect{0, 0, renderer.getScreenWidth(), BaseMetrics::values.headerHeight};
    ClockSettingsActivity rows;
    halClock.reset();
    rows.prepareRows();
    assert(!strcmp(rows.rowItems_[ITEM_SYNC].value, "12:34"));
    renderer.clearScreen();
    fui::GfxRendererFrame<1> ui(renderer, UI_10_FONT_ID, UI_12_FONT_ID, UI_12_FONT_ID);
    fui::HeaderProps props;
    const auto band = BaseTheme::prepareHeader(renderer, rect, "Clock", nullptr, true, ui.target, props);
    assert(!strcmp(props.status.clockText, "12:35"));
    fui::header(ui.frame, band, props);
    renderer.drawText(UI_10_FONT_ID, 32, rect.height + 20, rows.rowItems_[ITEM_SYNC].value);
    const auto expected = display.pixels;

    halClock.reset();
    powerManager.samples = gpio.samples = 0;
    rows.prepareRows();
    PreparedHeader header;
    header.capture(renderer, rect, "Clock", nullptr, true);
    assert(halClock.samples == 2 && powerManager.samples == 1 && gpio.samples == 1);

    struct Frame {
      GfxRenderer& renderer;
      PreparedHeader& header;
    } frame{renderer, header};
    const XpUiPaint bindings{&frame, nullptr, nullptr,
                             [](void*, uint32_t id, uint32_t gen) -> uint8_t { return id == 1 && gen == 1; },
                             [](void* ctx, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
                               auto& f = *static_cast<Frame*>(ctx);
                               f.header.paint(f.renderer);
                             }};
    XpUiCommand commands[3]{};
    commands[0].kind = XP_UI_CLEAR;
    commands[1].kind = XP_UI_PAGE;
    commands[1].resource = commands[1].generation = 1;
    commands[1].rect = {0, 0, static_cast<int16_t>(rect.width), static_cast<int16_t>(rect.height)};
    commands[2].kind = XP_UI_TEXT;
    commands[2].font = UI_10_FONT_ID;
    commands[2].rect = {32, static_cast<int16_t>(rect.height + 20), 150, 50};
    commands[2].text_len = 5;
    XpUiScene scene{commands, reinterpret_cast<const uint8_t*>(rows.rowItems_[ITEM_SYNC].value), nullptr, 1, 3, 6};
    assert(renderer.drawUiScene(scene, &bindings) && display.pixels == expected);
    compareSceneBands(renderer, display, scene, &bindings);
    assert(halClock.samples == 2 && powerManager.samples == 1 && gpio.samples == 1);
  }
}
