// Shared renderer facts for the catalog and Wi-Fi owners. The remaining
// catalog leaves provide radio and heap facts, transfer storage, input, the
// QR encoder and the buffered header, page icon and window refresh. No leaf
// calls into Rust.
#include <Arduino.h>
#include <BoardConfig.h>
#include <FreeInkUIIcon.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <WiFi.h>
#include <xp_catalog_physical.h>

#include <array>
#include <memory>
#include <new>
#include <string>

#include "MappedInputManager.h"
#include "components/CatalogScreens.h"
#if FREEINK_BAND_ONLY && FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <HalDisplay.h>

#endif
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "components/icons/opdsIcons.h"
#include "components/icons/search32.h"
#include "fontIds.h"
#include "network/HttpTransfer.h"

namespace fui = freeink::ui;

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
// CatalogActivity::downloadFile kept this state in HttpDownloader's stack Call.
struct CatalogTransfer {
  httptransfer::ClientStorage client;
  HalFile file;
  std::string disposition;
};
static_assert(sizeof(CatalogTransfer) <= XP_CATALOG_TRANSFER_WORDS * sizeof(void*) && alignof(CatalogTransfer) <= 8);

constexpr const freeink::Icon* icons[] = {&icon_page_first_32, &icon_page_prev_32, &icon_page_next_32,
                                          &icon_page_last_32};

#if !FREEINK_BAND_ONLY
[[gnu::noinline]] void paintHeader(const char* title, uint8_t search, XpUiRect content) {
  // Reuse the shared chrome instantiation while Rust owns content and routing.
  const auto fonts = uiScaleSpec();
  fui::GfxRendererFrame<24> frame(renderer, fonts.smallFontId, fonts.bodyFontId, fonts.titleFontId);
  frame.target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  const auto& theme = refreshSharedUiThemeTokens(frame.target);
  UiAppHost::UiScreen screen(frame.frame, theme);
  catalogScreenHeader(screen, renderer, title, {content.x, content.y, content.w, content.h},
                      search ? fui::bitmapFromIcon(icon_search_32) : fui::BitmapRef{},
                      search ? XP_UI_CATALOG_SEARCH : fui::NO_ACTION);
}

void paintPageIcon(XpUiRect r, uint8_t index) {
  if (index >= 4) return;
  auto target = makeUiTarget(renderer);
  target.bitmap({r.x, r.y, r.w, r.h}, fui::bitmapFromIcon(*icons[index]), fui::BitmapMode::Contain,
                fui::Paint::solid(fui::Color::Black));
}
#endif
}  // namespace

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
// The mask of a page link of the recorded list.
extern "C" const uint8_t* xp_native_page_icon(uint32_t index) {
  return index < std::size(icons) ? icons[index]->bits : nullptr;
}
#endif

// Keep the oriented device rectangle separate from the themed safe area.
// Both are sampled here, including after a change of orientation or touch.
extern "C" XpNetworkScreen xp_native_network_screen(XpUiListStyle* list, XpUiRect* safe, bool picker) {
  const auto device = UITheme::getContentArea(renderer);
  const auto themed = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  list->screen = {0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
  list->area = {int16_t(device.x), int16_t(device.y), int16_t(device.width), int16_t(device.height)};
  list->font = uiScaleSpec().bodyFontId;
  *safe = {int16_t(themed.x), int16_t(themed.y), int16_t(themed.width), int16_t(themed.height)};
  XpNetworkScreen facts{};
  if (!picker) facts.hints = UITheme::getInstance().getMetrics().buttonHintsHeight;
  facts.touch = mappedInputManager.hasTouch();
  if (picker) facts.language = static_cast<uint8_t>(I18N.getLanguage());
  facts.theme = GUI.homeThemeKind();
#ifdef OMIT_FONTS
  facts.omit_fonts = true;
#endif
  return facts;
}

const XpCatalogPhysical XP_CATALOG_PHYSICAL{
    []() -> int16_t { return BoardConfig::ACTIVE.headerOffsetY; },
    [](uint8_t query) -> uint8_t {
      switch (query) {
        case XP_CATALOG_WIFI_CONNECTED:
          return WiFi.status() == WL_CONNECTED;
        case XP_CATALOG_WIFI_ADDRESS:
          return WiFi.localIP() != IPAddress(0, 0, 0, 0);
        case XP_CATALOG_WIFI_RADIO_ON:
          return WiFi.getMode() != WIFI_MODE_NULL;
        default:
          return 0;
      }
    },
    [](uint8_t largest) -> uint32_t { return largest ? ESP.getMaxAllocHeap() : ESP.getFreeHeap(); },
    [](void* storage, XpCatalogTransfer* out, uint8_t disposition) {
      auto* transfer = new (storage) CatalogTransfer{};
      if (disposition) transfer->client.disposition = &transfer->disposition;
      *out = {&transfer->client, &transfer->file};
    },
    [](const void* storage) -> XpHttpBytes {
      const auto& value = static_cast<const CatalogTransfer*>(storage)->disposition;
      return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
    },
    [](void* storage) { std::destroy_at(static_cast<CatalogTransfer*>(storage)); },
    [](uint8_t home) -> uint8_t { return mappedInputManager.wasHomeGesture(static_cast<HomeButtonAction>(home)); },
#if !FREEINK_BAND_ONLY
    paintHeader,
    paintPageIcon,
    [](XpUiRect region, uint8_t begin) {
      // RustActivityAdapter::drawProgressWindow: clear bypasses clipping.
      static std::array<int, 4> saved{};
      if (!begin) {
        renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
        return;
      }
      const auto previous = renderer.getClipRect();
      saved = {previous[0], previous[1], previous[2], previous[3]};
      renderer.setClipRect(region.x, region.y, region.w, region.h);
      renderer.fillRect(region.x, region.y, region.w, region.h, false);
    },
#else
    nullptr,
    nullptr,
    nullptr,
#endif
    nullptr,
};

extern "C" void xp_native_catalog_window(XpUiRect region) {
  renderer.displayWindow(region.x, region.y, region.w, region.h);
}
