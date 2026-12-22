// Native leaves for the Rust catalog shell (app/catalog/shell.rs). The code
// is moved unchanged from CatalogUiActivity and CatalogActivity: theme and
// layout facts, radio and heap facts, transfer storage, input sampling, the
// QR encoder and the buffered header, page icon and window refresh. No leaf
// calls into Rust.
#include <Arduino.h>
#include <FreeInkUIIcon.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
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

#include "components/ListBandPresentation.h"
#endif
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "components/icons/opdsIcons.h"
#include "components/icons/search32.h"
#include "fontIds.h"
#include "network/HttpTransfer.h"
#include "util/QrUtils.h"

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

// CatalogUiActivity::searchButtonRect. BaseTheme::applyHeaderStatus sets the
// trailing size and action offset; only the title capital's optical drop
// needs the font, and Rust measures it.
[[gnu::noinline]] XpUiRect searchButtonRect(int16_t opticalDrop, int16_t bodyLine) {
  const int16_t minimum = refreshSharedUiThemeTokens(bodyLine).minTouchSize;
  constexpr int16_t headerButtonSize = 48;
  fui::HeaderProps header;
  const auto& m = UITheme::getInstance().getMetrics();
  const int16_t bandHeight = static_cast<int16_t>(m.headerHeight);
  const int16_t contentStrip = static_cast<int16_t>(m.batteryBarHeight);
  const int shift = BaseTheme::HEADER_STATUS_TOP - m.topPadding;
  const auto actionOffsetY =
      static_cast<int16_t>(contentStrip + (bandHeight - contentStrip - headerButtonSize) / 2 - 4 + opticalDrop - shift);
  const int16_t width = renderer.getScreenWidth(), height = renderer.getScreenHeight();
  const auto band = BaseTheme::headerBand(
      renderer, {0, static_cast<int16_t>(m.topPadding), width, static_cast<int16_t>(m.headerHeight)}, header);
  const auto rect =
      fui::ensureMinTouchRect({static_cast<int16_t>(band.right() - 12 - headerButtonSize),
                               static_cast<int16_t>(band.y + 4 + actionOffsetY), headerButtonSize, headerButtonSize},
                              minimum, {0, 0, width, height});
  return {rect.x, rect.y, rect.width, rect.height};
}

[[gnu::noinline]] void fillLayout(XpUiCatalogLayout* out, uint8_t kind, uint8_t notice) {
  auto target = makeUiTarget(renderer);
  auto& layout = *out;
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  const auto device = target.deviceContext();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  layout = {};
  auto& style = layout.list;
  style.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  style.area = {device.safeArea.left, device.safeArea.top,
                static_cast<int16_t>(device.width - device.safeArea.left - device.safeArea.right),
                static_cast<int16_t>(device.height - device.safeArea.top - device.safeArea.bottom)};
  style.font = fonts.bodyFontId;
  style.row_height = mappedInputManager.hasTouch() ? 0 : m.listRowHeight;
  style.row_gap = m.listRowGap;
  style.inset = m.listInset;
  style.padding = m.listSidePadding;
  style.scroll_width = m.listScrollWidth;
  style.radius = m.listRowRadius;
  style.selection = m.listSelectionStyle;
  style.scroll_left = m.listScrollSide;
  style.bold = m.listTitleBold;
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.small_font = fonts.smallFontId;
  layout.title_font = fonts.titleFontId;
  if (kind == XP_UI_CATALOG_BROWSER && notice) {
#ifdef OMIT_FONTS
    layout.notice_font = NOTOSANS_14_FONT_ID;
#else
    layout.notice_font = NOTOSANS_12_FONT_ID;
#endif
  }
  layout.top_padding = m.topPadding;
  layout.header_height = m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.tab_height = m.tabBarHeight;
  layout.side_padding = kind == XP_UI_CATALOG_EDITOR ? m.headerSidePadding : m.contentSidePadding;
  layout.touch = mappedInputManager.hasTouch();
  layout.popup_padding = m.optionPopupInnerPadding;
  layout.popup_gap = m.optionPopupItemSpacing;
  layout.popup_side_margin = m.optionPopupDialogSideMargin;
  layout.selection_padding = m.optionPopupSelectionVPadding;
  layout.popup_radius = m.popupCornerRadius;
  layout.popup_border = m.popupFrameThickness;
}

#if !FREEINK_BAND_ONLY
[[gnu::noinline]] void paintHeader(const char* title, uint8_t search) {
  // Reuse the shared chrome instantiation while Rust owns content and routing.
  const auto fonts = uiScaleSpec();
  fui::GfxRendererFrame<24> frame(renderer, fonts.smallFontId, fonts.bodyFontId, fonts.titleFontId);
  frame.target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  const auto& theme = refreshSharedUiThemeTokens(frame.target);
  UiAppHost::UiScreen screen(frame.frame, theme);
  catalogScreenHeader(screen, renderer, title, search ? fui::bitmapFromIcon(icon_search_32) : fui::BitmapRef{},
                      search ? XP_UI_CATALOG_SEARCH : fui::NO_ACTION);
}

void paintPageIcon(XpUiRect r, uint8_t index) {
  static constexpr const freeink::Icon* icons[] = {&icon_page_first_32, &icon_page_prev_32, &icon_page_next_32,
                                                   &icon_page_last_32};
  if (index >= 4) return;
  auto target = makeUiTarget(renderer);
  target.bitmap({r.x, r.y, r.w, r.h}, fui::bitmapFromIcon(*icons[index]), fui::BitmapMode::Contain,
                fui::Paint::solid(fui::Color::Black));
}
#endif
}  // namespace

const XpCatalogPhysical XP_CATALOG_PHYSICAL{
    fillLayout,
    [](XpUiCatalogLayout* layout, int16_t bodyLine) {
      const auto& tokens = refreshSharedUiThemeTokens(bodyLine);
      layout->space_md = tokens.spaceMd;
      layout->button_height = tokens.rowHeight;
      layout->control_radius = tokens.controlRadius;
    },
    searchButtonRect,
    [](int16_t* top, int16_t* bottom) {
      const auto margin = catalogContentMargin();
      *top = margin.top;
      *bottom = margin.bottom;
    },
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
    [](const void* receipt, uint32_t* previous) -> uint8_t {
      *previous = 0;
#if FREEINK_BAND_ONLY && FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      static_assert(sizeof(ListBandPresentation::Receipt) == 52 && sizeof(XpUiCommand) == 32);
      if (receipt && renderer.displayedSource() == receipt)
        *previous = ListBandPresentation::previousProgress(renderer,
                                                           *static_cast<const ListBandPresentation::Receipt*>(receipt));
      return display.supportsProgressWindow();
#else
      (void)receipt;
      return 0;
#endif
    },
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
    [](const uint8_t* text, size_t length, uint8_t version, uint8_t* bitmap, size_t bytes) {
      return QrUtils::encodeModules(text, length, version, bitmap, bytes);
    },
};

const XpCatalogWindow XP_CATALOG_WINDOW{
    [](XpUiRect region) { renderer.displayWindow(region.x, region.y, region.w, region.h); }};
