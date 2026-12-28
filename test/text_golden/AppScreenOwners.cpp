#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIGfxRenderer.h>
#include <FreeInkUIIcon.h>
#include <I18nKeys.h>
#include <PreparedGfxTarget.h>
#include <fontIds.h>
#include <xp_dialog.h>
#include <xp_ffi.h>
#include <xp_network_owner.h>
#include <xp_simple_screen.h>
#include <xp_ui_keyboard.h>

#include "OwnerFixture.h"
#include "OwnerFonts.h"
#include "SdGlyphGuard.h"
#include "components/RecordingUiTarget.h"
#include "components/icons/listIcons.h"
#include "components/themes/BaseTheme.h"
#include "physical_defaults.h"

extern "C" uint8_t xp_app_test_drain();
void testCrashBands(GfxRenderer&, HalDisplay&);
void setOwnerTestRenderer(GfxRenderer&);
extern "C" uint8_t xp_app_test_scene_paint(const XpUiScene*, const XpUiPaint*);

static void testRecordedClear(GfxRenderer& renderer, HalDisplay& display) {
  setOwnerTestRenderer(renderer);
  XpPageTarget page{};
  renderer.pageTarget(page);
  const auto& target = page.glyphs;
  auto* plan = xp_ui_plan_create(target.width, target.height, 24576);
  assert(plan);
  const auto saved = display.pixels;
  XpUiCommand command{};
  command.kind = XP_UI_CLEAR;
  const XpUiScene scene{&command, nullptr, nullptr, 0, 1};
  for (bool refuse : {false, true}) {
    display.pixels.fill(0x33);
    if (refuse) xp_ui_plan_refuse(plan);
    {
      GfxRenderer::RecordScope record(renderer, *plan);
      assert(xp_app_test_scene_paint(&scene, nullptr));
    }
    for (auto byte : display.pixels) assert(byte == 0x33);
    assert(xp_ui_plan_ready(plan) == !refuse);
    assert(xp_ui_plan_replay(plan, &target) == !refuse);
    for (auto byte : display.pixels) assert(byte == (refuse ? 0x33 : 0xff));
  }
  xp_ui_plan_drop(plan);
  display.pixels = saved;
}
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

#include "app_keyboard.inc"

namespace {
GfxRenderer* gfx;
HalDisplay* panel;
enum class Screen { Keyboard, Settings, Network, Confirmation, Message, Crash, Interval };
Screen screen;
bool releaseBands = false;
// The frozen field layout uses 20 px. Once the key painter acquires its
// target, the SDK key reference uses the real font advance, including in band replay.
bool paintingKeyboard = false;
XpAppText text(const char* value) { return {reinterpret_cast<const uint8_t*>(value), strlen(value)}; }
const char* chars(XpAppText value) { return reinterpret_cast<const char*>(value.data); }
XpUiRect bounds() { return {0, 0, int16_t(gfx->getScreenWidth()), int16_t(gfx->getScreenHeight())}; }
void listLayout(XpUiSettingsLayout& l) {
  l = {};
  l.safe = l.list.area = l.list.screen = bounds();
  l.list.font = l.fixed_font = UI_12_FONT_ID;
  l.small_font = UI_10_FONT_ID;
  l.list.row_height = 48;
  l.hints_height = 40;
  l.header_height = releaseBands ? 84 : 40;
  l.list.padding = l.spacing = 8;
}
void header(const XpUiCommand* c, const char* title, const char* subtitle = nullptr) {
  paintOwnerBaseHeader(*gfx, *c, title, subtitle);
}
void hints(bool keyboard = false) {
  paintOwnerBaseHints(*gfx, "« Back", "Select", keyboard ? "Left" : "Up", keyboard ? "Right" : "Down");
}
static constexpr StrId modeNames[] = {StrId::STR_JOIN_NETWORK, StrId::STR_CALIBRE_WIRELESS, StrId::STR_CREATE_HOTSPOT};
static constexpr StrId modeDetails[] = {StrId::STR_JOIN_DESC, StrId::STR_CALIBRE_DESC, StrId::STR_HOTSPOT_DESC};

}  // namespace
extern "C" void* xp_keyboard_launch() { return panel; }
extern "C" void xp_keyboard_release_launch(void*) {}
extern "C" void xp_keyboard_text_lock(void*, uint8_t) {}
extern "C" XpUiKeyboardLayouts xp_keyboard_layouts() { return ProductionKeyboardLayouts::layouts(); }
extern "C" void xp_keyboard_snapshot(void*, XpUiKeyboardViewLayout* l, uint16_t* configured, uint8_t* lang) {
  if (configured) *configured = 1;
  if (lang) *lang = 0;
  if (!l) return;
  *l = {};
  l->screen = l->content = bounds();
  l->font = UI_12_FONT_ID;
  l->small_font = UI_10_FONT_ID;
  l->hints_height = 40;
  l->header_height = releaseBands ? 84 : 40;
  l->spacing = 8;
  l->key_spacing = 6;
  l->key_height = 56;
  l->text_percent = 80;
  l->field_normal = 1;
  l->field_cursor = 2;
}
extern "C" void* xp_test_keyboard_plan() {
  paintingKeyboard = true;
  return gfx->currentPlan();
}
extern "C" void xp_keyboard_chrome(void*, const XpUiCommand* c, XpUiRect, XpAppText title, const XpAppText*) {
  if (c->resource == 1)
    header(c, chars(title));
  else if (c->resource == 2)
    hints(true);
  else
    drawSideButtonHints(*gfx, ">", "<");
}
extern "C" void xp_settings_shell_metrics(XpUiUtilityFacts* facts, XpUiSettingsLayout* l) {
  listLayout(*l);
  *facts = {};
  facts->width = l->list.screen.w;
  facts->height = l->list.screen.h;
  facts->metrics.body_font = l->list.font;
  facts->metrics.small_font = l->small_font;
  facts->metrics.hints_height = l->hints_height;
  facts->metrics.header_height = l->header_height;
  facts->metrics.spacing = l->spacing;
}
static void dialogLaunch(XpDialogLaunch* out) {
  *out = {};
  out->kind = screen == Screen::Message    ? XP_DIALOG_MESSAGE
              : screen == Screen::Interval ? XP_DIALOG_INTERVAL
                                           : XP_DIALOG_CONFIRMATION;
  out->interval = {0, uint16_t(StrId::STR_NONE_OPT), uint16_t(StrId::STR_NONE_OPT), 3, 0, 10, 1, 2, 0, 0};
  out->message_font = UI_10_FONT_ID;
  out->refresh = XP_UI_FAST;
  out->name = text("Dialog");
  out->heading = text("Confirm");
  out->body = text("Continue?");
  out->cancel = text("Back");
  out->confirm = text("Yes");
}
extern "C" void xp_dialog_log(const char*, uint8_t, uint32_t) {}
static void themeSnapshot(XpAppTheme*, XpUiUtilityFacts* facts) {
  *facts = {};
  facts->width = bounds().w;
  facts->height = bounds().h;
  auto& l = facts->metrics;
  l.body_font = l.small_font = l.title_font = l.readout_font = UI_12_FONT_ID;
  l.spacing = l.popup_gap = l.selection_padding = 8;
  l.hints_height = 40;
  l.popup_padding = 12;
  l.popup_side_margin = 20;
}
extern "C" void xp_dialog_footer(XpUiRect clip, const XpAppText* l) {
  paintOwnerBaseHints(*gfx, chars(l[0]), chars(l[1]), chars(l[2]), chars(l[3]), &clip);
}
extern "C" const XpNetworkModesPhysical XP_NETWORK_MODES_PHYSICAL{
    [](void*, XpUiSettingsLayout* l) { listLayout(*l); },
    [](void*) {
      XpNetworkModeRows rows{};
      rows.count = 3;
      rows.icons[0] = icon_wifi_32_bits;
      rows.icons[1] = icon_library_32_bits;
      rows.icons[2] = icon_radio_tower_32_bits;
      for (uint16_t i = 0; i < rows.count; ++i) {
        rows.keys[i][0] = uint16_t(modeNames[i]);
        rows.keys[i][1] = uint16_t(modeDetails[i]);
      }
      return rows;
    },
    [](int32_t, uint16_t) {},
    [](uint8_t) {},
};

GfxRenderer renderer(display);

int main(int argc, char** argv) {
  assert(argc == 2 || argc == 3);
  static const bool guard = argc == 3 && std::string_view(argv[2]) == "guard";
  releaseBands = guard || (argc == 3 && std::string_view(argv[2]) == "release");
  screen = static_cast<Screen>(atoi(argv[1]));
  panel = &display;
  gfx = &renderer;
  renderer.begin();
  const auto faces = ownerFonts();
  EpdFont regular(faces.small), bold(faces.smallBold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  if (screen == Screen::Crash) {
    testRecordedClear(renderer, display);
    testCrashBands(renderer, display);
    return 0;
  }
  auto legacy = appTestLegacy();
  auto runtime = appTestRuntime();
  auto resources = appTestResources();
  resources.theme_snapshot = themeSnapshot;
  auto epub = unexpectedEpubLeaves();
  epub.child_header = [](XpUiRect rect, XpAppText title, uint8_t list) {
    assert(!list);
    XpUiCommand command{};
    command.rect = rect;
    header(&command, chars(title));
  };
  epub.log = [](uint8_t, XpAppText, XpAppText) {};
  runtime.render_lock = []() -> void* { return panel; };
  runtime.render_try_lock = runtime.render_lock;
  runtime.ble_before_screen_change = [](uint8_t) -> uint8_t { return 1; };
  legacy.create = [](const XpAppLaunch*) -> void* { return panel; };
  legacy.facts = [](const void*, uint8_t, uint8_t) -> XpAppLegacyFacts {
    XpAppLegacyFacts facts{};
    facts.kind = XP_APP_NETWORK_MODE;
    return facts;
  };
  resources.translate = [](uint16_t id) { return text(xp_i18n_get(0, id)); };
  resources.buffer_allocate = [](XpAppMemoryDomain, size_t bytes) { return static_cast<uint8_t*>(calloc(1, bytes)); };
  resources.buffer_release = [](XpAppMemoryDomain, uint8_t* data) { free(data); };
  resources.paint_scene = [](const XpUiScene* s, const XpUiPaint* p) -> uint8_t {
    auto paint = [s](const XpUiPaint* resources) {
      if (!releaseBands) return paintAppFallback(s, resources);
      return paintReleaseOwner(static_cast<XpSimpleScreen>(screen), s, resources, guard);
    };
    if (screen != Screen::Settings) return paint(p);
    // The comparison shell supplies the same version as the band fixture.
    // Only the header differs from the real root's synchronous callbacks.
    static decltype(p->resource) resource;
    assert(!resource);
    resource = p->resource;
    auto fixture = *p;
    fixture.resource = [](void* context, const XpGlyphTarget* target, const XpUiCommand* command, XpUiRect clip) {
      constexpr uint32_t settingsHeader = 0x80000001;  // xp_ui::settings::view::HEADER
      if (command->resource == settingsHeader)
        header(command, xp_i18n_get(0, uint16_t(StrId::STR_SETTINGS_TITLE)), "1.2.3");
      else
        resource(context, target, command, clip);
    };
    const auto result = paint(&fixture);
    resource = nullptr;
    return result;
  };
  resources.refresh = [](uint8_t) {
    checkAppPublicationBeforeRefresh();
    checkOwnerRestored();
    gfx->displayBuffer(HalDisplay::FAST_REFRESH);
  };
  resources.footer_draw = [](const XpAppText* l) {
    paintOwnerBaseHints(*gfx, chars(l[0]), chars(l[1]), chars(l[2]), chars(l[3]));
  };
  resources.text_draw = [](const XpUiCommand* c, XpUiRect clip, XpAppText t) { gfx->drawUiText(*c, clip, chars(t)); };
  resources.text_width = [](XpAppText t, int32_t, uint8_t) -> int32_t { return t.len * 8; };
  resources.line_height = [](int32_t font) -> int32_t {
    return paintingKeyboard ? gfx->getFontMap().data(font)->advanceY : 20;
  };
  const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
  XpAppCompatibility compat{};
  assert(xp_app_init(&platform, &compat) == XP_APP_OK);
  auto navigate = [] {
    XpAppEvent event{.kind = XP_APP_NAVIGATE};
    event.value.navigate.kind = screen == Screen::Network                                        ? XP_APP_NETWORK_MODE
                                : screen == Screen::Message                                      ? XP_APP_MESSAGE
                                : (screen == Screen::Confirmation || screen == Screen::Interval) ? XP_APP_DIALOG
                                                                                                 : XP_APP_SETTINGS;
    XpDialogLaunch dialog{};
    if (event.value.navigate.kind == XP_APP_DIALOG) {
      dialogLaunch(&dialog);
      event.value.navigate.value.dialog = &dialog;
    }
    const XpAppMessageLaunch message{text("Continue?"), 0, UI_10_FONT_ID};
    if (screen == Screen::Message) event.value.navigate.value.message = &message;
    if (screen == Screen::Network) {
      event.kind = XP_APP_ADOPT_REPLACE;
      event.value.adopt_replace = panel;
    }
    if (xp_app_event(&event) != XP_APP_ACCEPTED) std::exit(1);
    if (xp_app_test_pending_kind()) xp_app_test_drain();
  };
  if (screen == Screen::Keyboard) {
    const XpAppKeyboardLaunch launch{text("Keyboard"), text("Hello"), 32, 0};
    assert(xp_app_keyboard_push(&launch) && xp_app_test_drain());
  } else if (screen != Screen::Message)
    navigate();
  auto render = [&] {
    if (screen == Screen::Message)
      navigate();
    else {
      XpAppRenderToken token{panel};
      xp_app_render(&token);
      paintingKeyboard = false;
    }
  };
  if (releaseBands) {
    if (guard) {
      runReleaseOwner(renderer, [&] {
        sdGuard::begin(renderer, screen == Screen::Settings ? "Settings" : "Network", renderer.getScreenWidth());
        render();
        sdGuard::finish();
      });
      sdGuard::summary();
    } else {
      runReleaseOwner(renderer, render);
    }
    return 0;
  }
  if (screen == Screen::Interval) {
    runAppOverlay(renderer, display, render);
    return 0;
  }
  const char* names[] = {"Keyboard", "SettingsRoot", "NetworkModes", "Confirmation", "StartupMessage"};
  runAppPixelMatrix(renderer, display, names[static_cast<unsigned>(screen)],
                    screen == Screen::Settings || screen == Screen::Keyboard || screen == Screen::Network, render);
}
