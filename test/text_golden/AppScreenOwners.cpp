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
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}

struct KeyboardEntryActivity {
  static void paintKey(GfxRenderer&, const XpUiCommand&, const XpUiKeyboardPaintKey&, uint8_t, bool, bool);
};
#define tr(key) xp_i18n_get(0, uint16_t(StrId::key))
#include "app_keyboard.inc"
#undef tr

namespace {
GfxRenderer* gfx;
HalDisplay* panel;
enum class Screen { Keyboard, Settings, Network, Confirmation, Message, Crash, Interval };
Screen screen;
bool releaseBands = false;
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
void bitmap(const XpUiCommand& command, XpUiRect clip, const freeink::Icon& icon) {
  const auto old = gfx->getClipRect();
  gfx->setClipRect(clip.x, clip.y, clip.w, clip.h);
  fui::GfxRendererTarget target(*gfx);
  const auto r = command.rect;
  RecordingUiTarget recording(target, *gfx);
  recording.bitmap({r.x, r.y, r.w, r.h}, fui::bitmapFromIcon(icon), fui::BitmapMode::Contain,
                   fui::Paint::solid(command.paint == 1 ? fui::Color::White : fui::Color::Black), fui::Rotation::None);
  gfx->setClipRect(old[0], old[1], old[2], old[3]);
}
const char* localized(StrId id) { return xp_i18n_get(0, uint16_t(id)); }
static constexpr StrId modeNames[] = {StrId::STR_JOIN_NETWORK, StrId::STR_CALIBRE_WIRELESS, StrId::STR_CREATE_HOTSPOT};
static constexpr StrId modeDetails[] = {StrId::STR_JOIN_DESC, StrId::STR_CALIBRE_DESC, StrId::STR_HOTSPOT_DESC};

}  // namespace
extern "C" void xp_keyboard_launch(void*, XpAppKeyboardLaunch* out) { *out = {text("Keyboard"), text("Hello"), 32, 0}; }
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
extern "C" void xp_keyboard_draw_key(void*, const XpUiCommand* c, const XpUiKeyboardPaintKey* key, uint8_t layout,
                                     uint8_t symbols, uint8_t modeAbc) {
  KeyboardEntryActivity::paintKey(*gfx, *c, *key, layout, symbols, modeAbc);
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
extern "C" void xp_settings_shell_paint(const XpUiCommand* c, XpUiRect clip, const char* title, uint8_t icon) {
  static constexpr const freeink::Icon* icons[] = {&icon_settings_32, &icon_smartphone_32, &icon_book_open_32,
                                                   &icon_pointer_32,  &icon_library_32,    &icon_wifi_32};
  if (icon)
    bitmap(*c, clip, *icons[icon - 1]);
  else
    header(c, title, "1.2.3");
}
extern "C" void xp_dialog_launch(void*, XpDialogLaunch* out) {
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
extern "C" void xp_dialog_release_launch(void*) {}
extern "C" void xp_dialog_log(void*, uint8_t, uint32_t) {}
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
extern "C" XpUiMetrics xp_dialog_metrics(void*) {
  return {nullptr, [](void*, int32_t, const uint8_t*, uint16_t n, uint8_t) -> int32_t { return n * 8; },
          [](void*, int32_t) -> int32_t { return 20; }};
}
extern "C" void xp_dialog_footer(void*, XpUiRect clip, const XpAppText* l) {
  paintOwnerBaseHints(*gfx, chars(l[0]), chars(l[1]), chars(l[2]), chars(l[3]), &clip);
}
extern "C" const XpNetworkModesPhysical XP_NETWORK_MODES_PHYSICAL{
    [](void*, XpUiSettingsLayout* l) { listLayout(*l); },
    [](void*) -> XpUiSettingsResources {
      return {
          nullptr,
          [](void*, uint16_t index, XpUiSettingsRow* row) -> uint8_t {
            *row = {
                localized(modeNames[index]), localized(modeDetails[index]), nullptr, uint32_t(index + 1), 0, 0, 1, 0};
            return 1;
          },
          [](void*, const char* t, int32_t, uint8_t) -> int32_t { return strlen(t) * 8; },
          [](void*, const char*, int32_t, uint8_t, uint8_t, int16_t) -> int32_t { return 20; },
          [](void*, int32_t) -> int32_t { return 20; },
          3,
          0};
    },
    [](void*, const XpUiCommand* c, XpUiRect clip) {
      if (c->resource == XP_UI_NETWORK_HEADER)
        header(c, "File Transfer");
      else if (c->resource == XP_UI_NETWORK_FOOTER)
        hints();
      else {
        const auto index = (c->resource - 1) / 4;
        if (c->kind == XP_UI_BITMAP) {
          const freeink::Icon* icons[] = {&icon_wifi_32, &icon_library_32, &icon_radio_tower_32};
          bitmap(*c, clip, *icons[index]);
        } else {
          gfx->drawUiText(*c, clip, localized((c->resource - 1) % 4 == 0 ? modeNames[index] : modeDetails[index]));
        }
      }
    },
    [](int32_t, uint16_t) {},
    [](uint8_t) {},
    [](void*, uint8_t, uint8_t) {}};

int main(int argc, char** argv) {
  assert(argc == 2 || argc == 3);
  static const bool guard = argc == 3 && std::string_view(argv[2]) == "guard";
  releaseBands = guard || (argc == 3 && std::string_view(argv[2]) == "release");
  screen = static_cast<Screen>(atoi(argv[1]));
  GfxRenderer renderer(display);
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
    testCrashBands(renderer, display);
    return 0;
  }
  auto legacy = appTestLegacy();
  auto runtime = appTestRuntime();
  auto resources = appTestResources();
  resources.theme_snapshot = themeSnapshot;
  auto epub = unexpectedEpubLeaves();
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
    if (!releaseBands) return paintAppFallback(s, p);
    const XpSimpleScreen kind = screen == Screen::Message    ? XP_SIMPLE_MESSAGE
                                : screen == Screen::Interval ? XP_SIMPLE_DIALOG
                                                             : static_cast<XpSimpleScreen>(screen);
    return paintReleaseOwner(kind, s, p, guard);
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
  resources.text_box_height = [](XpAppText, XpAppTextLayout) -> int32_t { return 20; };
  resources.line_height = [](int32_t) -> int32_t { return 20; };
  const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
  XpAppCompatibility compat{};
  assert(xp_app_init(&platform, &compat) == XP_APP_OK);
  auto navigate = [] {
    XpAppEvent event{.kind = XP_APP_NAVIGATE};
    event.value.navigate.kind = screen == Screen::Network                                        ? XP_APP_NETWORK_MODE
                                : screen == Screen::Message                                      ? XP_APP_MESSAGE
                                : (screen == Screen::Confirmation || screen == Screen::Interval) ? XP_APP_DIALOG
                                                                                                 : XP_APP_SETTINGS;
    if (screen == Screen::Network) {
      event.kind = XP_APP_ADOPT_REPLACE;
      event.value.adopt_replace = panel;
    }
    if (xp_app_event(&event) != XP_APP_ACCEPTED) std::exit(1);
    if (xp_app_test_pending_kind()) xp_app_test_drain();
  };
  if (screen == Screen::Keyboard) {
    assert(xp_app_keyboard_push(panel) && xp_app_test_drain());
  } else if (screen != Screen::Message)
    navigate();
  auto render = [&] {
    if (screen == Screen::Message)
      navigate();
    else {
      XpAppRenderToken token{panel};
      xp_app_render(&token);
    }
  };
  if (releaseBands) {
    if (guard) {
      runReleaseOwner(renderer, [&] {
        const char* name = screen == Screen::Keyboard   ? "Keyboard"
                           : screen == Screen::Settings ? "Settings"
                           : screen == Screen::Network  ? "Network"
                           : screen == Screen::Message  ? "StartupMessage"
                                                        : "Confirmation";
        sdGuard::begin(renderer, name, renderer.getScreenWidth());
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
