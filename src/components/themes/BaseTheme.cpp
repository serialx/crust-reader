#include <GfxRenderer.h>
#if XP_UI_PREPARED_TEXT
#include <PreparedScreenText.h>
#endif
#include <BoardConfig.h>
#include <FreeInkUIGfxRenderer.h>
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <HalStorage.h>
#include <Logging.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string>

#include "BaseTheme.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PresentationSource.h>
#include <esp_memory_utils.h>

#include "activities/RenderLock.h"
#include "components/ListBandPresentation.h"
#include "components/PopupPresentation.h"
#endif
#include "I18n.h"
#include "RecentBooksStore.h"
#include "clippings/SelectionGeometry.h"
#include "components/HeaderBackTapTarget.h"
#include "components/PreparedStatusPreview.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UIThemeTokens.h"
#include "components/UiAppHelpers.h"
#include "components/icons/bookmark.h"
#include "components/icons/cover.h"
#include "components/icons/headerIcons.h"
#include "fontIds.h"

void BaseTheme::setCheckboxRow(freeink::ui::ListItem& item, const bool checked) {
  item.value = nullptr;
  item.toggle = true;
  item.toggleChecked = checked;
}

// Internal constants
namespace {
constexpr int homeMenuMargin = 20;
constexpr int homeMarginTop = 30;
constexpr int subtitleY = 738;
constexpr int bookmarkStatusIconWidth = 16;
constexpr int bookmarkStatusIconHeight = 14;
constexpr int bookmarkStatusIconGap = 4;
constexpr int bookmarkStatusIconTopCrop = 2;

void drawBookmarkStatusIcon(const GfxRenderer& renderer, const int x, const int y) {
  constexpr int bytesPerRow = bookmarkStatusIconWidth / 8;
  for (int row = 0; row < bookmarkStatusIconHeight; ++row) {
    for (int col = 0; col < bookmarkStatusIconWidth; ++col) {
      const uint8_t byte = BookmarkStatusIcon[(row + bookmarkStatusIconTopCrop) * bytesPerRow + col / 8];
      const uint8_t mask = 1U << (7 - (col % 8));
      renderer.drawPixel(x + col, y + row, (byte & mask) != 0);
    }
  }
}

}  // namespace

void BaseTheme::drawBatteryOutline(const GfxRenderer& renderer, int x, int y, int battWidth, int rectHeight) {
  // Top line
  renderer.drawLine(x + 1, y, x + battWidth - 3, y);
  // Bottom line
  renderer.drawLine(x + 1, y + rectHeight - 1, x + battWidth - 3, y + rectHeight - 1);
  // Left line
  renderer.drawLine(x, y + 1, x, y + rectHeight - 2);
  // Battery end
  renderer.drawLine(x + battWidth - 2, y + 1, x + battWidth - 2, y + rectHeight - 2);
  renderer.drawPixel(x + battWidth - 1, y + 3);
  renderer.drawPixel(x + battWidth - 1, y + rectHeight - 4);
  renderer.drawLine(x + battWidth - 0, y + 4, x + battWidth - 0, y + rectHeight - 5);
}

void BaseTheme::drawBatteryLightningBolt(const GfxRenderer& renderer, int boltX, int boltY) {
  // Draw lightning bolt (white/inverted on black fill for visibility)
  renderer.drawLine(boltX + 4, boltY + 0, boltX + 5, boltY + 0, false);
  renderer.drawLine(boltX + 3, boltY + 1, boltX + 4, boltY + 1, false);
  renderer.drawLine(boltX + 2, boltY + 2, boltX + 5, boltY + 2, false);
  renderer.drawLine(boltX + 3, boltY + 3, boltX + 4, boltY + 3, false);
  renderer.drawLine(boltX + 2, boltY + 4, boltX + 3, boltY + 4, false);
  renderer.drawLine(boltX + 1, boltY + 5, boltX + 4, boltY + 5, false);
  renderer.drawLine(boltX + 2, boltY + 6, boltX + 3, boltY + 6, false);
  renderer.drawLine(boltX + 1, boltY + 7, boltX + 2, boltY + 7, false);
}

void BaseTheme::fillBatteryIcon(const GfxRenderer& renderer, Rect rect, uint16_t percentage) const {
  paintBatteryFill(renderer, rect, percentage, gpio.isUsbConnected(), 0);
}

void BaseTheme::paintBatteryFill(const GfxRenderer& renderer, Rect rect, uint16_t percentage, bool charging,
                                 uint8_t style) {
  if (style == 1) {
    if (charging) {
      // Solid fill when charging so lightning bolt is visible
      renderer.fillRect(rect.x + 2, rect.y + 2, rect.width - 5, rect.height - 4);
      drawBatteryLightningBolt(renderer, rect.x + 4, rect.y + 2);
    } else {
      if (percentage > 10) {
        renderer.fillRect(rect.x + 2, rect.y + 2, 3, rect.height - 4);
      }
      if (percentage > 40) {
        renderer.fillRect(rect.x + 6, rect.y + 2, 3, rect.height - 4);
      }
      if (percentage > 70) {
        renderer.fillRect(rect.x + 10, rect.y + 2, 3, rect.height - 4);
      }
    }
    return;
  }
  const int maxFillWidth = rect.width - 5;
  const int fillHeight = rect.height - 4;
  if (maxFillWidth <= 0 || fillHeight <= 0) {
    return;
  }
  // +1 to round up so we always fill at least one pixel
  int filledWidth = percentage * maxFillWidth / 100 + 1;
  if (filledWidth > maxFillWidth) {
    filledWidth = maxFillWidth;
  }

  // When charging, ensure minimum fill so lightning bolt is fully visible
  constexpr int minFillForBolt = 8;
  if (charging && filledWidth < minFillForBolt) {
    filledWidth = std::min(minFillForBolt, maxFillWidth);
  }

  renderer.fillRect(rect.x + 2, rect.y + 2, filledWidth, fillHeight);

  if (charging) {
    drawBatteryLightningBolt(renderer, rect.x + 4, rect.y + 2);
  }
}

void BaseTheme::drawBatteryLeft(const GfxRenderer& renderer, Rect rect, const bool showPercentage) const {
  const uint16_t percentage = powerManager.getBatteryPercentage();
  const Rect iconRect = drawBatteryLabelAndOutline(renderer, rect, showPercentage, percentage);
  fillBatteryIcon(renderer, iconRect, percentage);
}

Rect BaseTheme::drawBatteryLabelAndOutline(const GfxRenderer& renderer, Rect rect, bool showPercentage,
                                           uint16_t percentage) {
  // Center the icon on the digits' ink, which sits a font-dependent distance
  // below the text line's top (the font scales with uiScale).
  int y = rect.y + 6;
  const auto fontIt = renderer.getFontMap().find(SMALL_FONT_ID);
  if (fontIt != renderer.getFontMap().end()) {
    if (const auto glyph = fontIt->second.getGlyph('0', EpdFontFamily::REGULAR)) {
      const int inkTop = renderer.getFontAscenderSize(SMALL_FONT_ID) - static_cast<int>(glyph->top);
      y = rect.y + inkTop + (static_cast<int>(glyph->height) - rect.height) / 2;
    }
  }

  if (showPercentage) {
    const auto percentageText = std::to_string(percentage) + "%";
    renderer.drawText(SMALL_FONT_ID, rect.x + batteryPercentSpacing + rect.width, rect.y, percentageText.c_str());
  }

  const Rect iconRect{rect.x, y, rect.width, rect.height};
  drawBatteryOutline(renderer, rect.x, y, rect.width, rect.height);
  return iconRect;
}

void BaseTheme::drawCoverPlaceholder(const GfxRenderer& renderer, Rect rect) {
  if (rect.width <= 0 || rect.height <= 0) return;
  const int topHeight = rect.height / 3;
  renderer.fillRect(rect.x, rect.y, rect.width, rect.height, false);
  renderer.fillRect(rect.x, rect.y + topHeight, rect.width, rect.height - topHeight, true);
  renderer.drawRect(rect.x, rect.y, rect.width, rect.height, true);
  constexpr int ICON_SIZE = 32;
  if (rect.width >= ICON_SIZE + 4 && topHeight >= ICON_SIZE + 4) {
    const int insetX = std::min(24, (rect.width - ICON_SIZE) / 2);
    const int insetY = std::min(24, (topHeight - ICON_SIZE) / 2);
    renderer.drawIcon(CoverIcon, rect.x + insetX, rect.y + insetY, ICON_SIZE);
  }
}

bool BaseTheme::drawCoverThumbFill(const GfxRenderer& renderer, const Bitmap& bitmap, Rect slot, const int xOffset) {
  if (slot.width <= 0 || slot.height <= 0) return false;
  // xOffset nudges the centered art sideways; the clip stays on the slot.
  const int x = slot.x + (slot.width - bitmap.getWidth()) / 2 + xOffset;
  const int y = slot.y + (slot.height - bitmap.getHeight()) / 2;
  const auto clip = renderer.getClipRect();
  const int left = std::max(slot.x, clip[0]);
  const int top = std::max(slot.y, clip[1]);
  renderer.setClipRect(left, top, std::max(0, std::min(slot.x + slot.width, clip[0] + clip[2]) - left),
                       std::max(0, std::min(slot.y + slot.height, clip[1] + clip[3]) - top));
  const bool drawn = renderer.drawBitmap(bitmap, x, y, bitmap.getWidth(), bitmap.getHeight());
  renderer.setClipRect(clip[0], clip[1], clip[2], clip[3]);
  return drawn;
}

void BaseTheme::drawProgressBar(const GfxRenderer& renderer, Rect rect, const size_t current, const size_t total) {
  if (!total) return;
  logProgressBar(current, total);
  paintProgressBar(renderer, rect, current, total);
}

void BaseTheme::logProgressBar(size_t current, size_t total) {
  const int percent = static_cast<int>((static_cast<uint64_t>(current) * 100) / total);
  LOG_DBG("UI", "Drawing progress bar: current=%u, total=%u, percent=%d", current, total, percent);
}

void BaseTheme::paintProgressBar(const GfxRenderer& renderer, Rect rect, size_t current, size_t total) {
  if (!total) return;
  // Use 64-bit arithmetic to avoid overflow for large files
  const int percent = static_cast<int>((static_cast<uint64_t>(current) * 100) / total);

  // Draw outline
  renderer.drawRect(rect.x, rect.y, rect.width, rect.height);

  // Draw filled portion
  const int fillWidth = (rect.width - 4) * percent / 100;
  if (fillWidth > 0) {
    renderer.fillRect(rect.x + 2, rect.y + 2, fillWidth, rect.height - 4);
  }

  // Draw percentage text centered below bar
  const std::string percentText = std::to_string(percent) + "%";
  renderer.drawCenteredText(UI_10_FONT_ID, rect.y + rect.height + PROGRESS_LABEL_GAP, percentText.c_str());
}

// Centre hint labels by text height, wrapping to at most two lines.
void BaseTheme::drawHintLabel(const GfxRenderer& renderer, const int fontId, const char* label, const int x,
                              const int boxWidth, const int boxTop, const int boxHeight) {
  constexpr int textPadding = 4;  // keeps a wrapped label off the button's border
  const int maxTextWidth = boxWidth - (textPadding * 2);

#if XP_UI_PREPARED_TEXT
  if (PreparedScreenText::native(renderer, fontId, label, maxTextWidth, {x, boxTop, boxWidth - 1, boxHeight})) return;
#endif
  const int textHeight = renderer.getTextHeight(fontId);
  const int textWidth = renderer.getTextWidth(fontId, label);
  if (textWidth <= maxTextWidth) {
    const int textY = boxTop + std::max(1, (boxHeight - textHeight) / 2);
    renderer.drawText(fontId, x + (boxWidth - 1 - textWidth) / 2, textY, label);
    return;
  }

  // Spaced by the glyph height, not getLineHeight() — that returns the font's
  // full advanceY (leading included), which stacks two lines taller than the
  // button and clips the second one.
  constexpr int lineGap = 2;
  const int step = textHeight + lineGap;
  const auto lines = renderer.wrappedText(fontId, label, maxTextWidth, 2);
  const int block = static_cast<int>(lines.size()) * step - lineGap;
  int lineY = boxTop + std::max(1, (boxHeight - block) / 2);
  for (const auto& line : lines) {
    const int lineWidth = renderer.getTextWidth(fontId, line.c_str());
    renderer.drawText(fontId, x + (boxWidth - 1 - lineWidth) / 2, lineY, line.c_str());
    lineY += step;
  }
}

bool BaseTheme::buttonHintsHidden() { return gpio.hasTouch() || !BoardConfig::hasHorizontalKeys(); }

void BaseTheme::drawButtonHints(GfxRenderer& renderer, const char* btn1, const char* btn2, const char* btn3,
                                const char* btn4) const {
  if (buttonHintsHidden()) {
    return;
  }

  const GfxRenderer::Orientation orig_orientation = renderer.getOrientation();
  renderer.setOrientation(GfxRenderer::Orientation::Portrait);

  const int pageHeight = renderer.getScreenHeight();
  constexpr int buttonWidth = 106;
  constexpr int buttonHeight = BaseMetrics::values.buttonHintsHeight;
  constexpr int buttonY = BaseMetrics::values.buttonHintsHeight;  // Distance from bottom
  // Keyed to the portrait panel width: the 528-wide X3 gets more spacing than
  // the 480-wide boards (X4, X4 Pro, and the other 800x480 panels).
  constexpr int narrowButtonPositions[] = {25, 130, 245, 350};
  constexpr int wideButtonPositions[] = {38, 154, 268, 384};
  const int* buttonPositions = renderer.getScreenWidth() >= 528 ? wideButtonPositions : narrowButtonPositions;
  const char* labels[] = {btn1, btn2, btn3, btn4};
  const bool grayscale = renderer.getRenderMode() != GfxRenderer::BW && !renderer.grayPlanesAreAbsolute();

  for (int i = 0; i < 4; i++) {
    // Only draw if the label is non-empty
    if (labels[i] != nullptr && labels[i][0] != '\0') {
      const int x = buttonPositions[i];
      // Zero gray-plane bits leave the monochrome hint from the base pass intact.
#if XP_UI_PREPARED_TEXT
      if (PreparedScreenText::replaying(renderer) && !grayscale) {
        renderer.fillRect(x, pageHeight - buttonY, buttonWidth, buttonHeight, true);
        renderer.fillRect(x + 1, pageHeight - buttonY + 1, buttonWidth - 2, buttonHeight - 2, false);
      } else
#endif
      {
        renderer.fillRect(x, pageHeight - buttonY, buttonWidth, buttonHeight, grayscale);
        if (grayscale) continue;
        renderer.drawRect(x, pageHeight - buttonY, buttonWidth, buttonHeight);
      }
      drawHintLabel(renderer, UI_10_FONT_ID, labels[i], x, buttonWidth, pageHeight - buttonY, buttonHeight);
    }
  }

  renderer.setOrientation(orig_orientation);
}

void BaseTheme::drawSideButtonHints(const GfxRenderer& renderer, const char* topBtn, const char* bottomBtn) const {
  if (gpio.hasTouch()) {
    return;
  }

#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  const bool placeLabels = !PreparedScreenText::replaying(renderer);
#else
  constexpr bool placeLabels = true;
#endif
  const int screenWidth = renderer.getScreenWidth();
  constexpr int buttonWidth = BaseMetrics::values.sideButtonHintsWidth;  // Width on screen (height when rotated)
  constexpr int buttonHeight = 80;                                       // Height on screen (width when rotated)
  constexpr int buttonMargin = 4;

  if (gpio.hasEdgeSideButtons()) {
    // Edge-button layout (X3, X4 Pro): Up on left side, Down on right side, positioned higher
    constexpr int x3ButtonY = 155;

    if (topBtn != nullptr && topBtn[0] != '\0') {
      const int leftX = buttonMargin;
      renderer.drawRect(leftX, x3ButtonY, buttonWidth, buttonHeight);
      const int textWidth = placeLabels ? renderer.getTextWidth(SMALL_FONT_ID, topBtn) : 0;
      const int textHeight = placeLabels ? renderer.getTextHeight(SMALL_FONT_ID) : 0;
      const int textX = leftX + (buttonWidth - textHeight) / 2;
      const int textY = x3ButtonY + (buttonHeight + textWidth) / 2;
      renderer.drawTextRotated90CW(SMALL_FONT_ID, textX, textY, topBtn);
    }

    if (bottomBtn != nullptr && bottomBtn[0] != '\0') {
      const int rightX = screenWidth - buttonMargin - buttonWidth;
      renderer.drawRect(rightX, x3ButtonY, buttonWidth, buttonHeight);
      const int textWidth = placeLabels ? renderer.getTextWidth(SMALL_FONT_ID, bottomBtn) : 0;
      const int textHeight = placeLabels ? renderer.getTextHeight(SMALL_FONT_ID) : 0;
      const int textX = rightX + (buttonWidth - textHeight) / 2;
      const int textY = x3ButtonY + (buttonHeight + textWidth) / 2;
      renderer.drawTextRotated90CW(SMALL_FONT_ID, textX, textY, bottomBtn);
    }
  } else {
    // X4 layout: Both buttons stacked on right side
    constexpr int topButtonY = 345;
    const char* labels[] = {topBtn, bottomBtn};
    const int x = screenWidth - buttonMargin - buttonWidth;

    if (topBtn != nullptr && topBtn[0] != '\0') {
      renderer.drawLine(x, topButtonY, x + buttonWidth - 1, topButtonY);
      renderer.drawLine(x, topButtonY, x, topButtonY + buttonHeight - 1);
      renderer.drawLine(x + buttonWidth - 1, topButtonY, x + buttonWidth - 1, topButtonY + buttonHeight - 1);
    }

    if ((topBtn != nullptr && topBtn[0] != '\0') || (bottomBtn != nullptr && bottomBtn[0] != '\0')) {
      renderer.drawLine(x, topButtonY + buttonHeight, x + buttonWidth - 1, topButtonY + buttonHeight);
    }

    if (bottomBtn != nullptr && bottomBtn[0] != '\0') {
      renderer.drawLine(x, topButtonY + buttonHeight, x, topButtonY + 2 * buttonHeight - 1);
      renderer.drawLine(x + buttonWidth - 1, topButtonY + buttonHeight, x + buttonWidth - 1,
                        topButtonY + 2 * buttonHeight - 1);
      renderer.drawLine(x, topButtonY + 2 * buttonHeight - 1, x + buttonWidth - 1, topButtonY + 2 * buttonHeight - 1);
    }

    for (int i = 0; i < 2; i++) {
      if (labels[i] != nullptr && labels[i][0] != '\0') {
        const int y = topButtonY + i * buttonHeight;
        const int textWidth = placeLabels ? renderer.getTextWidth(SMALL_FONT_ID, labels[i]) : 0;
        const int textHeight = placeLabels ? renderer.getTextHeight(SMALL_FONT_ID) : 0;
        const int textX = x + (buttonWidth - textHeight) / 2;
        const int textY = y + (buttonHeight + textWidth) / 2;
        renderer.drawTextRotated90CW(SMALL_FONT_ID, textX, textY, labels[i]);
      }
    }
  }
}

// Slightly inside the side padding: the battery's boxed glyph and the clock
// digits read wider than text/cover ink on the same line, so flush placement
// looks like it overhangs the content columns.
namespace {
int headerBandTopShift() { return BaseTheme::HEADER_STATUS_TOP - UITheme::getInstance().getMetrics().topPadding; }
}  // namespace

int BaseTheme::headerStatusInset() { return HEADER_STATUS_EDGE_INSET; }

void BaseTheme::applyHeaderStatus(const GfxRenderer& renderer, freeink::ui::HeaderProps& props,
                                  const HeaderSample* sample) {
  const ThemeMetrics& metrics = UITheme::getInstance().getMetrics();
  auto& status = props.status;

  // Status text stays at the fixed small font on every screen: FONT_LABEL is
  // bound to SMALL_FONT_ID by makeUiTarget() (FUI screens) and drawHeader()
  // (passive frames), while the uiScale FONT_SMALL is for list subtitles.
  status.battery.text.font = freeink::ui::GfxRendererTarget::FONT_LABEL;

  status.showBattery = true;
  const uint16_t percentage = sample ? sample->percentage : powerManager.getBatteryPercentage();
  status.battery.percent = static_cast<uint8_t>(percentage > 100 ? 100 : percentage);
  status.battery.charging = sample ? sample->charging : gpio.isUsbConnected();
  // Static label buffers: headers draw on the single render task, and the
  // strings only need to outlive the fui::header() call that consumes them.
  static char percentText[8];
  if (SETTINGS.hideBatteryPercentage != CrossPointSettings::HIDE_BATTERY_PERCENTAGE::HIDE_ALWAYS) {
    snprintf(percentText, sizeof(percentText), "%u%%", static_cast<unsigned>(percentage));
    status.battery.label = percentText;
  }
  status.battery.glyphWidth = 16;
  status.battery.glyphHeight = 12;
  status.battery.gap = batteryPercentSpacing;
  status.batteryLeft = false;
  status.edgeInset = static_cast<int16_t>(headerStatusInset());

  constexpr int16_t headerButtonSize = 48;
  const int16_t bandHeight = static_cast<int16_t>(metrics.headerHeight);
  const int16_t strip = HEADER_STATUS_HEIGHT;
  const int titleFontId = uiScaleSpec().titleFontId;
  int16_t opticalDrop = 0;
  const auto* font = renderer.getFontMap().font(titleFontId, EpdFontFamily::REGULAR);
  if (font && font->data && font->data->advanceY > 0) {
    EpdGlyph decoded;
    if (const auto* capital = font->getGlyph('H', decoded)) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if (font->data->glyphMissCtx && renderer.recordingPlan())
        xp_font_screen_page_pixels(renderer.getFontMap().raw(), titleFontId, "H", 1);
#endif
      const auto* face = font->data;
      // Align icons to the centre of a capital at the scaled line height.
      const int drop2 = 2 * (face->ascender - capital->top) + capital->height - face->advanceY;
      opticalDrop =
          static_cast<int16_t>((drop2 * renderer.getLineHeight(titleFontId) + face->advanceY) / (2 * face->advanceY));
    }
  }
  props.leadingSize = headerButtonSize;
  props.trailingSize = headerButtonSize;
  props.leadingStyles = freeink::ui::plainStyles(freeink::ui::Paint::solid(freeink::ui::Color::Black));
  const int16_t contentStrip = static_cast<int16_t>(metrics.batteryBarHeight);
  const int shift = headerBandTopShift();
  props.actionOffsetY =
      static_cast<int16_t>(contentStrip + (bandHeight - contentStrip - headerButtonSize) / 2 - 4 + opticalDrop - shift);
  // headerBand lowers only the band's top edge by headerOffsetY, which moves a
  // centered title half as far as the buttons; the second half goes here.
  props.titleOffsetY = static_cast<int16_t>(contentStrip / 2 + (BoardConfig::ACTIVE.headerOffsetY - shift) / 2);
  status.stripHeight = strip;
  status.clockCentered = false;

  // The user's setting alone controls the clock; themes cannot hide or center it.
  static char clockText[10];
  if (sample) {
    status.clockText = sample->clock[0] ? sample->clock : nullptr;
  } else if (SETTINGS.clockShowInHeader && halClock.isAvailable() &&
             halClock.formatTime(clockText, sizeof(clockText), SETTINGS.clockFormat == 1)) {
    status.clockText = clockText;
  }
}

freeink::ui::Rect BaseTheme::headerBand(const GfxRenderer& renderer, const freeink::ui::Rect rect,
                                        freeink::ui::HeaderProps& props) {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto l = static_cast<int16_t>(left);
  const auto r = static_cast<int16_t>(right);
  // Move the top edge to the shared status slot without moving the header's
  // bottom edge or changing the available content area below it.
  const int16_t shift = static_cast<int16_t>(headerBandTopShift());
  const int16_t offset = static_cast<int16_t>(BoardConfig::ACTIVE.headerOffsetY + shift);
  props.bleed = freeink::ui::Insets{0, r, 0, l};
  const int corner = BoardConfig::ACTIVE.cornerRadius;
  props.status.edgeInset = static_cast<int16_t>(props.status.edgeInset + std::max(0, corner - std::min(left, right)));
  return freeink::ui::Rect{static_cast<int16_t>(rect.x + l), static_cast<int16_t>(rect.y + offset),
                           static_cast<int16_t>(rect.width - l - r), static_cast<int16_t>(rect.height - offset)};
}

// Keep the ordinary header's properties in the SDK paint frame, as on the buffered path.
[[gnu::always_inline]] static inline freeink::ui::Rect configureHeader(
    const GfxRenderer& renderer, Rect rect, const char* title, const char* subtitle, bool backButton,
    const freeink::ui::GfxRendererTarget& target, const freeink::ui::ThemeTokens& tokens,
    freeink::ui::HeaderProps& props, const HeaderSample* sample = nullptr) {
  namespace fui = freeink::ui;
  props.title = title;
  props.rightLabel = subtitle;  // firmware headers right-align the secondary text
  // Battery + clock chrome and their title reserves live in the FreeInkUI
  // header component; this only fills the values from settings and metrics.
  BaseTheme::applyHeaderStatus(renderer, props, sample);
  // Callers pass a full-width header rect; headerBand fits it to the board's bezel.
  const fui::Rect band =
      BaseTheme::headerBand(renderer,
                            fui::Rect{static_cast<int16_t>(rect.x), static_cast<int16_t>(rect.y),
                                      static_cast<int16_t>(rect.width), static_cast<int16_t>(rect.height)},
                            props);
  if (rect.height < UITheme::getInstance().getMetrics().headerHeight) {
    // Short bands (home) are not split into strip + content row: the title
    // centers on the band, clear of the band's bottom edge.
    props.titleOffsetY = 0;
  }
  // Tappable back button leading the band on touch boards, so every pushed
  // screen offers a visible way out beside the edge-swipe gesture. This frame
  // registers no hit rects, so the rect is recorded in HeaderBackTapTarget and
  // MappedInputManager folds taps on it into Button::Back. Same geometry as
  // the FUI header's leading slot (applyHeaderStatus set the size/offset) so
  // the recorded rect matches the drawn button.
  const int16_t backBtnSize = props.leadingSize;
  const bool showBackButton = backButton && title != nullptr && gpio.hasTouch();
  if (showBackButton) {
    props.leadingIcon = fui::bitmapFromIcon(icon_header_back_32);
    props.leadingAction = 1;  // any non-NO_ACTION id: paints the button, routing is via HeaderBackTapTarget
    HeaderBackTapTarget::set(band.x + 4, band.y + 4 + props.actionOffsetY, backBtnSize, backBtnSize);
  } else {
    HeaderBackTapTarget::clear();
  }
  props.borderEdges = fui::EdgeBottom;
  props.titleText = tokens.titleText;
  props.titleText.align = tokens.headerTitleAlign;
  // Compact Home titles use a 12px visible gap below the clock. Centering
  // font line boxes in the short band does not achieve this because the clock
  // and title have different ink metrics, especially on inset panels.
  // Adjust only the title, never the clock, band bottom, cover, or menu.
  if (title && props.status.clockText && rect.height < UITheme::getInstance().getMetrics().headerHeight &&
      props.titleText.align == fui::TextAlign::Left) {
    const fui::Rect clockInk =
        target.inkBounds(props.status.battery.text.font, props.status.clockText, props.status.battery.text);
    // GfxRendererTarget returns the line box for any non-ASCII label.
    // Only vertical ink is needed here, so avoid measuring the hidden tail.
    const auto* p = reinterpret_cast<const unsigned char*>(title);
    while (*p && *p < 128) ++p;
    const fui::Rect titleInk = *p ? fui::Rect{0, 0, 0, target.lineHeight(props.titleText.font)}
                                  : target.inkBounds(props.titleText.font, title, props.titleText);
    const int clockTop = band.y + (props.status.stripHeight - clockInk.height) / 2;
    const int titleTop = band.y + (band.height - target.lineHeight(props.titleText.font)) / 2 + titleInk.y;
    // Reserve six pixels under the visible title before the cover tile starts.
    constexpr int clockTitleGap = 12;
    const int targetTop = std::min(clockTop + clockInk.height + clockTitleGap, band.bottom() - titleInk.height - 6);
    props.titleOffsetY = static_cast<int16_t>(std::max(0, targetTop - titleTop));
  }
  props.subtitleText = tokens.smallText;
  props.styles = tokens.popup;
  props.sidePadding = tokens.headerSidePadding;
  // Align compact Home book titles with the clock's actual left inset.
  // Keep other headers and centered titles on their existing theme padding.
  if (title && rect.height < UITheme::getInstance().getMetrics().headerHeight &&
      props.titleText.align == fui::TextAlign::Left) {
    props.sidePadding = props.status.edgeInset;
  }
  // Underline only under a titled header: an untitled band (Lyra home screen)
  // historically drew no rule, and the old themes keyed the line on the title.
  if (title != nullptr && props.styles.normal.border.kind == fui::PaintKind::None && tokens.headerUnderline > 0) {
    props.styles.normal.border = fui::Paint::solid(fui::Color::Black);
    props.styles.normal.borderWidth = tokens.headerUnderline;
  }
  return band;
}

freeink::ui::Rect BaseTheme::prepareHeader(const GfxRenderer& renderer, Rect rect, const char* title,
                                           const char* subtitle, bool backButton,
                                           const freeink::ui::GfxRendererTarget& target,
                                           freeink::ui::HeaderProps& props, const HeaderSample* sample) {
  return configureHeader(renderer, rect, title, subtitle, backButton, target, refreshSharedUiThemeTokens(target), props,
                         sample);
}

void BaseTheme::drawHeader(const GfxRenderer& renderer, Rect rect, const char* title, const char* subtitle,
                           const bool backButton) const {
  // Every activity header renders through the FreeInkUI header + battery
  // indicator components, styled by the active theme's tokens (padding,
  // centering, underline). Non-interactive frame: no hit rects registered.
  namespace fui = freeink::ui;
  const auto spec = uiScaleSpec();
  fui::GfxRendererFrame<1> ui(renderer, spec.smallFontId, spec.bodyFontId, spec.titleFontId);
  const auto& tokens = refreshSharedUiThemeTokens(ui.target);
  ui.target.setFont(fui::GfxRendererTarget::FONT_SMALL, SMALL_FONT_ID);
  ui.target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  fui::HeaderProps props;
  const auto band = configureHeader(renderer, rect, title, subtitle, backButton, ui.target, tokens, props);
  fui::header(ui.frame, band, props);
}

void BaseTheme::drawSubHeader(const GfxRenderer& renderer, Rect rect, const char* label, const char* rightLabel) const {
  constexpr int labelGap = 10;
  const int contentWidth = std::max(0, rect.width - BaseMetrics::values.contentSidePadding * 2);

  int labelWidth = contentWidth;
  if (rightLabel) {
    auto truncatedRightLabel = renderer.truncatedText(SMALL_FONT_ID, rightLabel, contentWidth, EpdFontFamily::REGULAR);
    const int rightLabelWidth = renderer.getTextWidth(SMALL_FONT_ID, truncatedRightLabel.c_str());
    renderer.drawText(SMALL_FONT_ID, rect.x + rect.width - BaseMetrics::values.contentSidePadding - rightLabelWidth,
                      rect.y + 7, truncatedRightLabel.c_str());
    labelWidth = std::max(0, contentWidth - rightLabelWidth - labelGap);
  }

  if (labelWidth > 0) {
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
    if (PreparedScreenText::native(renderer, UI_12_FONT_ID, label, labelWidth,
                                   {rect.x + BaseMetrics::values.contentSidePadding, rect.y, 0, 0}))
      return;
#endif
    auto truncatedLabel = renderer.truncatedText(UI_12_FONT_ID, label, labelWidth, EpdFontFamily::REGULAR);
    renderer.drawText(UI_12_FONT_ID, rect.x + BaseMetrics::values.contentSidePadding, rect.y, truncatedLabel.c_str(),
                      true, EpdFontFamily::REGULAR);
  }
}

// Draw the "Recent Book" cover card on the home screen
// TODO: Refactor method to make it cleaner, split into smaller methods

Rect BaseTheme::popupBounds(const GfxRenderer& renderer, const char* message) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const int marginX = metrics.popupMarginX;
  const int marginY = metrics.popupMarginY;
  const EpdFontFamily::Style popupFontFamily = metrics.popupTextBold ? EpdFontFamily::BOLD : EpdFontFamily::REGULAR;
  // Scale y position proportionally to screen height
  const int y = static_cast<int>(renderer.getScreenHeight() * metrics.popupTopOffsetRatio);
  const int textWidth = renderer.getTextWidth(UI_12_FONT_ID, message, popupFontFamily);
  const int textHeight = renderer.getLineHeight(UI_12_FONT_ID);
  const int w = textWidth + marginX * 2;
  const int h = textHeight + marginY * 2;
  const int x = (renderer.getScreenWidth() - w) / 2;

  return Rect{x, y, w, h};
}

void BaseTheme::paintPopup(const GfxRenderer& renderer, const char* message, const Rect& layout) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const auto [x, y, w, h] = layout;
  const int frameThickness = metrics.popupFrameThickness;
  const auto popupFontFamily = metrics.popupTextBold ? EpdFontFamily::BOLD : EpdFontFamily::REGULAR;
  const bool useRoundedPopup = metrics.popupCornerRadius > 0;
  if (useRoundedPopup) {
    renderer.fillRoundedRect(x - frameThickness, y - frameThickness, w + frameThickness * 2, h + frameThickness * 2,
                             metrics.popupCornerRadius + frameThickness, Color::White);
    renderer.fillRoundedRect(x, y, w, h, metrics.popupCornerRadius, Color::Black);
  } else {
    renderer.fillRect(x - frameThickness, y - frameThickness, w + frameThickness * 2, h + frameThickness * 2, true);
    renderer.fillRect(x, y, w, h, false);
  }

  const int textX = x + metrics.popupMarginX;
  const int textY = y + metrics.popupMarginY + metrics.popupTextBaselineOffsetY;
  renderer.drawText(UI_12_FONT_ID, textX, textY, message, metrics.popupTextInverted, popupFontFamily);
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
void refreshPopup(const GfxRenderer& renderer) { renderer.displayBuffer(HalDisplay::FAST_REFRESH); }

bool drawSourcePopup(const GfxRenderer& renderer, const PopupRequest& request,
                     const PresentationSource* provided = nullptr) {
  if (!display.usesBandPath()) return false;
  auto draw = [&] {
    auto* source = provided ? provided : renderer.presentationSource();
    const bool needsOwnedLabel = request.message && !esp_ptr_in_drom(request.message);
    if (!provided && (!source || needsOwnedLabel || OwnedPresentation::from(renderer.displayedSource())))
      return presentTransientPopup(const_cast<GfxRenderer&>(renderer), request);
    if (!source) return false;
    struct Submission {
      const PopupRequest& request;
      bool drawn;
    } update{request, false};
    source->withPresentationRows(
        [](void* raw, PresentationRows& rows) {
          auto& update = *static_cast<Submission*>(raw);
          update.drawn = rows.popup && rows.popup(rows.owner, update.request);
        },
        &update);
    return update.drawn || (!provided && presentTransientPopup(const_cast<GfxRenderer&>(renderer), request));
  };
  if (RenderLock::heldByCaller()) return draw();
  RenderLock lock(RenderLock::Mode::Try);
  return lock.ownsLock() && draw();
}
}  // namespace

extern GfxRenderer renderer;
extern "C" bool xp_native_popup_band(const uint8_t* message, XpUiRect* bounds, int32_t percent, bool white) {
  if (!display.usesBandPath()) return false;
  const char* text = reinterpret_cast<const char*>(message);
  auto box = text ? BaseTheme::popupBounds(renderer, text) : Rect{bounds->x, bounds->y, bounds->w, bounds->h};
  const PopupRequest request{text, box, percent, refreshPopup};
  if (white) {
    // A refused transient leaves the last complete screen visible until the list draws.
    if (RenderLock::heldByCaller()) ListBandPresentation::showWhitePopup(renderer, request);
  } else {
    drawSourcePopup(renderer, request);
  }
  *bounds = {static_cast<int16_t>(box.x), static_cast<int16_t>(box.y), static_cast<int16_t>(box.width),
             static_cast<int16_t>(box.height)};
  return true;
}

bool BaseTheme::drawPopupFrom(const GfxRenderer& renderer, const PresentationSource& source, const char* message,
                              const Rect& box, int progress) {
  return drawSourcePopup(renderer, {message, box, progress, refreshPopup}, &source);
}
#endif

Rect BaseTheme::drawPopup(const GfxRenderer& renderer, const char* message) const {
  const auto bounds = popupBounds(renderer, message);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    drawSourcePopup(renderer, {message, bounds, 0, refreshPopup});
    return bounds;
  }
#endif
  paintPopup(renderer, message, bounds);
  renderer.displayBuffer();
  return bounds;
}

void BaseTheme::fillPopupProgress(const GfxRenderer& renderer, const Rect& layout, const int progress) const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    drawSourcePopup(renderer, {nullptr, layout, progress, refreshPopup});
    return;
  }
#endif
  const auto bar = paintPopupProgress(renderer, layout, progress);
  if (bar.width > 0 && bar.height > 0) renderer.displayWindow(bar.x, bar.y, bar.width, bar.height);
}

Rect BaseTheme::paintPopupProgress(const GfxRenderer& renderer, const Rect& layout, const int progress) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const int barHeight = metrics.popupProgressBarHeight;
  const int barWidth =
      std::max(0, layout.width - metrics.popupMarginX * 2);  // twice the margin in drawPopup to match text width
  const int barX = layout.x + (layout.width - barWidth) / 2;
  const int barY = layout.y + layout.height - metrics.popupMarginY / 2 - barHeight / 2 - 1;
  if (barWidth <= 0 || barHeight <= 0) {
    return Rect{};
  }

  const int scaledProgress = metrics.popupProgressClampPercent ? std::clamp(progress, 0, 100) : progress;
  const int fillWidth = barWidth * scaledProgress / 100;

  if (metrics.popupProgressDrawOutline) {
    renderer.drawRect(barX, barY, barWidth, barHeight, 1, metrics.popupProgressOutlineInverted);
  }
  if (fillWidth > 0) {
    renderer.fillRect(barX, barY, fillWidth, barHeight, metrics.popupProgressFillInverted);
  }
  return Rect{barX, barY, barWidth, barHeight};
}

namespace {
// Native callers sample on demand. The settings preview keeps those operands for band replay.
struct LiveStatus {
  template <typename T, typename Read>
  static T sample(T PreparedStatusPreview::*, Read read) {
    return read();
  }

  static bool clock(char (&out)[9], bool twelve) {
    return halClock.isAvailable() && halClock.formatTime(out, sizeof(out), twelve);
  }

  static void battery(const GfxRenderer& renderer, Rect rect, bool showPercentage) {
    GUI.drawBatteryLeft(renderer, rect, showPercentage);
  }
};

struct PreviewStatus {
  PreparedStatusPreview& frame;

  template <typename T, typename Read>
  T sample(T PreparedStatusPreview::* field, Read read) const {
    if (!frame.captured) frame.*field = read();
    return frame.*field;
  }

  bool clock(char (&out)[9], bool twelve) const {
    if (!frame.captured) {
      frame.validClock = halClock.isAvailable() && halClock.formatTime(frame.clock, sizeof(frame.clock), twelve);
    }
    if (frame.validClock) memcpy(out, frame.clock, sizeof(out));
    return frame.validClock;
  }

  void battery(const GfxRenderer& renderer, Rect rect, bool showPercentage) const {
    const auto percentage =
        sample(&PreparedStatusPreview::batteryPercent, [] { return powerManager.getBatteryPercentage(); });
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
    Rect icon = rect;
    if (PreparedScreenText::replaying(renderer)) {
      if (showPercentage) PreparedScreenText::replayNext(renderer);
      icon.y = frame.batteryIconY;
      BaseTheme::drawBatteryOutline(renderer, icon.x, icon.y, icon.width, icon.height);
    } else {
      icon = BaseTheme::drawBatteryLabelAndOutline(renderer, rect, showPercentage, percentage);
      frame.batteryIconY = icon.y;
    }
#else
    const auto icon = BaseTheme::drawBatteryLabelAndOutline(renderer, rect, showPercentage, percentage);
#endif
    const auto style = sample(&PreparedStatusPreview::batteryStyle, [] { return GUI.batteryFillStyle(); });
    const auto charging = sample(&PreparedStatusPreview::charging, [] { return gpio.isUsbConnected(); });
    BaseTheme::paintBatteryFill(renderer, icon, percentage, charging, style);
  }
};

template <typename Source>
void paintStatus(const Source& source, GfxRenderer& renderer, float bookProgress, int currentPage, int pageCount,
                 std::string title, int paddingBottom, int textYOffset, bool fillMargin, bool isPageBookmarked,
                 bool pageCountEstimated) {
  const auto metrics = source.sample(&PreparedStatusPreview::metrics, [] {
    const auto& theme = UITheme::getInstance().getMetrics();
    return PreparedStatusPreview::Metrics{theme.statusBarHorizontalMargin, theme.batteryWidth, theme.batteryHeight};
  });
  int orientedMarginTop, orientedMarginRight, orientedMarginBottom, orientedMarginLeft;
  renderer.getOrientedViewableTRBL(&orientedMarginTop, &orientedMarginRight, &orientedMarginBottom,
                                   &orientedMarginLeft);
  const auto sb = source.sample(&PreparedStatusPreview::spec, [] { return SETTINGS.statusBarSpec(); });
  const bool showStatusBarTextLane = sb.textLaneVisible(
      source.sample(&PreparedStatusPreview::laneClockAvailable, [] { return halClock.isAvailable(); }));
  const auto screenHeight = renderer.getScreenHeight();
  const int statusHeight = source.sample(&PreparedStatusPreview::statusHeight, [fillMargin] {
    return fillMargin ? UITheme::getReaderStatusBarHeight() : UITheme::getStatusBarHeight();
  });
  auto textY =
      screenHeight - statusHeight - orientedMarginBottom - paddingBottom - 4 + UITheme::getStatusBarOffsetY(renderer);

  // The side clusters sit in the bottom corners: clear the panel's rounded corners too.
  const int corner = BoardConfig::ACTIVE.bottomCornerRadius != 0 ? BoardConfig::ACTIVE.bottomCornerRadius
                                                                 : BoardConfig::ACTIVE.cornerRadius;
  const int leftClusterX = metrics.horizontalMargin + std::max(orientedMarginLeft, corner) + 1;
  const int rightClusterX =
      renderer.getScreenWidth() - metrics.horizontalMargin - std::max(orientedMarginRight, corner);
  int leftClusterWidth = 0;
  int rightClusterWidth = 0;
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  // The preview has no bookmark. These widths only position labels saved in its layout pass.
  const bool placeLabels = !std::is_same_v<Source, PreviewStatus> || !PreparedScreenText::replaying(renderer);
#else
  constexpr bool placeLabels = true;
#endif

  if (sb.showBookProgressPercent || sb.showChapterPageCount) {
    // Right aligned text for progress counter
    char progressStr[32];

    // Draw the estimate marker separately so it can use the next UI font size.
    const bool showEstimate = pageCountEstimated && sb.showChapterPageCount;

    if (sb.showBookProgressPercent && sb.showChapterPageCount) {
      snprintf(progressStr, sizeof(progressStr), "%d/%d  %.0f%%", currentPage, pageCount, bookProgress);
    } else if (sb.showBookProgressPercent) {
      snprintf(progressStr, sizeof(progressStr), "%.0f%%", bookProgress);
    } else {
      snprintf(progressStr, sizeof(progressStr), "%d/%d", currentPage, pageCount);
    }

    const int progressTextWidth = placeLabels ? renderer.getTextWidth(SMALL_FONT_ID, progressStr) : 0;
    const int estimateWidth = showEstimate ? renderer.getTextWidth(UI_10_FONT_ID, "~") : 0;
    constexpr int estimateGap = 2;
    const int estimateSpacing = showEstimate ? estimateGap : 0;
    const int progressX = rightClusterX - estimateWidth - estimateSpacing - progressTextWidth;
    if (showEstimate) {
      const int estimateY = textY + (renderer.getLineHeight(SMALL_FONT_ID) - renderer.getLineHeight(UI_10_FONT_ID)) / 2;
      renderer.drawText(UI_10_FONT_ID, progressX, estimateY, "~");
    }
    renderer.drawText(SMALL_FONT_ID, progressX + estimateWidth + estimateSpacing, textY, progressStr);

    rightClusterWidth += estimateWidth + estimateSpacing + progressTextWidth;
  }

  // Draw Progress Bar
  if (sb.showsProgressBar()) {
    size_t progress;
    if (sb.progressBarMode == CrossPointSettings::STATUS_BAR_PROGRESS_BAR::BOOK_PROGRESS) {
      progress = static_cast<size_t>(bookProgress);
    } else {
      // Chapter progress
      progress = (pageCount > 0) ? (static_cast<float>(currentPage) / pageCount) * 100 : 0;
    }
    if (BoardConfig::isEegoA4() && fillMargin) {
      // EEGO A4: a slim line hugging the bottom bezel instead of a slab filling
      // the bottom inset. Its top row sits edgeGap px above the panel edge and
      // it fills down to the edge, so no gap shows under it at any viewing
      // angle. Both ends stop where the rounded corners start to cut in.
      constexpr int edgeGap = 7;
      const int barY = screenHeight - edgeGap - sb.progressBarHeightPx - paddingBottom;
      const int radius = corner;
      const int d = std::max(0, radius - edgeGap);
      const int intrusion =
          radius > 0 ? static_cast<int>(std::ceil(radius - std::sqrt(static_cast<float>(radius * radius - d * d)))) : 0;
      const int barLeft = std::max(orientedMarginLeft, intrusion + 1);
      const int barRight = renderer.getScreenWidth() - std::max(orientedMarginRight, intrusion + 1);
      const int barWidth = std::max(0, barRight - barLeft) * static_cast<int>(std::min<size_t>(progress, 100)) / 100;
      renderer.fillRect(barLeft, barY, barWidth, sb.progressBarHeightPx + edgeGap, true);
    } else {
      const int barMarginLeft = fillMargin ? 0 : orientedMarginLeft;
      const int barMarginRight = fillMargin ? 0 : orientedMarginRight;
      const int progressBarMaxWidth = renderer.getScreenWidth() - barMarginLeft - barMarginRight;
      const int progressBarY = renderer.getScreenHeight() - orientedMarginBottom - sb.progressBarHeightPx -
                               paddingBottom + (fillMargin ? 1 : 0);
      const int barWidth = progressBarMaxWidth * progress / 100;
      const int barHeight = sb.progressBarHeightPx + (fillMargin ? orientedMarginBottom - 1 : 0);
      renderer.fillRect(barMarginLeft, progressBarY, barWidth, barHeight, true);
    }
  }

  // Draw Battery
  const bool showBatteryPercentage = sb.showBatteryPercent;

  if (sb.showBattery) {
    const Rect rect{leftClusterX + leftClusterWidth, textY, metrics.batteryWidth, metrics.batteryHeight};
    source.battery(renderer, rect, showBatteryPercentage);
    int batteryWidth = metrics.batteryWidth;
    if (showBatteryPercentage && placeLabels) {
      const auto percentage =
          source.sample(&PreparedStatusPreview::layoutPercent, [] { return powerManager.getBatteryPercentage(); });
      // width of icon + spacing + text for layout purposes
      batteryWidth += BaseTheme::batteryPercentSpacing +
                      renderer.getTextWidth(SMALL_FONT_ID, (std::to_string(percentage) + "%").c_str());
    }

    leftClusterWidth += batteryWidth;
  }

  // Draw Clock (any board whose RTC probe succeeded)
  if (sb.showsClock()) {
    char timeBuf[9];
    if (source.clock(timeBuf, sb.clock12h)) {
      const int clockTextWidth = placeLabels ? renderer.getTextWidth(SMALL_FONT_ID, timeBuf) : 0;
      int clockX = 0;
      // Position to the left or right of the progress text (with a small gap)
      if (sb.clockMode == CrossPointSettings::STATUS_BAR_CLOCK_LEFT) {
        clockX = leftClusterX + leftClusterWidth + (leftClusterWidth > 0 ? 10 : 0);
        leftClusterWidth += clockTextWidth + 10;
      } else if (sb.clockMode == CrossPointSettings::STATUS_BAR_CLOCK_RIGHT) {
        clockX = rightClusterX - rightClusterWidth - (rightClusterWidth > 0 ? 10 : 0) - clockTextWidth;
        rightClusterWidth += clockTextWidth + 10;
      }
      renderer.drawText(SMALL_FONT_ID, clockX, textY, timeBuf);
    }
  }

  // Draw Bookmark
  if (showStatusBarTextLane && isPageBookmarked) {
    const int bookmarkGap = leftClusterWidth > 0 ? bookmarkStatusIconGap : 0;
    const int bookmarkX = leftClusterX + leftClusterWidth + bookmarkGap;
    const int bookmarkY = textY + 5;
    drawBookmarkStatusIcon(renderer, bookmarkX, bookmarkY);
    leftClusterWidth += bookmarkStatusIconWidth + bookmarkGap;
  }

  const char* titleText = title.c_str();
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  if constexpr (std::is_same_v<Source, PreviewStatus>) {
    if (PreparedScreenText::preparingOrReplaying(renderer)) titleText = source.frame.title;
  }
#endif
  if (*titleText) {
    textY -= textYOffset;
    // Centered chapter title text
    // Page width minus existing content with 30px padding on each side
    const int rendererableScreenWidth =
        renderer.getScreenWidth() - (metrics.horizontalMargin * 2) - orientedMarginLeft - orientedMarginRight;

    const int titleMarginLeft = leftClusterWidth + 30;
    const int titleMarginRight = rightClusterWidth + 30;

    // Attempt to center title on the screen, but if title is too wide then later we will center it within the
    // available space.
    int titleMarginLeftAdjusted = std::max(titleMarginLeft, titleMarginRight);
    int availableTitleSpace = rendererableScreenWidth - 2 * titleMarginLeftAdjusted;

#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
    if constexpr (std::is_same_v<Source, PreviewStatus>) {
      if (PreparedScreenText::replayNext(renderer)) return;
    }
#endif
    int titleWidth = renderer.getTextWidth(SMALL_FONT_ID, titleText);
    if (titleWidth > availableTitleSpace) {
      // Not enough space to center on the screen, center it within the remaining space instead
      availableTitleSpace = rendererableScreenWidth - titleMarginLeft - titleMarginRight;
      titleMarginLeftAdjusted = titleMarginLeft;
    }
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
    if constexpr (std::is_same_v<Source, PreviewStatus>) {
      if (PreparedScreenText::native(
              renderer, SMALL_FONT_ID, titleText, availableTitleSpace,
              {titleMarginLeftAdjusted + metrics.horizontalMargin + orientedMarginLeft, textY, availableTitleSpace, 0}))
        return;
    }
#endif
    if (titleWidth > availableTitleSpace) {
      title = renderer.truncatedText(SMALL_FONT_ID, title.c_str(), availableTitleSpace);
      titleWidth = renderer.getTextWidth(SMALL_FONT_ID, title.c_str());
    }

    renderer.drawText(SMALL_FONT_ID,
                      titleMarginLeftAdjusted + metrics.horizontalMargin + orientedMarginLeft +
                          (availableTitleSpace - titleWidth) / 2,
                      textY, title.c_str());
  }
}

}  // namespace

void BaseTheme::drawStatusBar(GfxRenderer& renderer, const float bookProgress, const int currentPage,
                              const int pageCount, std::string title, const int paddingBottom, const int textYOffset,
                              const bool fillMargin, const bool isPageBookmarked, const bool pageCountEstimated) {
  LiveStatus source;
  paintStatus(source, renderer, bookProgress, currentPage, pageCount, std::move(title), paddingBottom, textYOffset,
              fillMargin, isPageBookmarked, pageCountEstimated);
}

void PreparedStatusPreview::paint(GfxRenderer& renderer) {
  if (!captured) {
    hintsHeight = UITheme::getInstance().getMetrics().buttonHintsHeight;
    if (SETTINGS.statusBarTitle == CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE)
      title = tr(STR_EXAMPLE_BOOK);
    else if (SETTINGS.statusBarTitle == CrossPointSettings::STATUS_BAR_TITLE::CHAPTER_TITLE)
      title = tr(STR_EXAMPLE_CHAPTER);
  }
  const char* bufferedTitle = title;
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  if (PreparedScreenText::preparingOrReplaying(renderer)) bufferedTitle = "";
#endif
  paintStatus(PreviewStatus{*this}, renderer, 75, 8, 32, bufferedTitle, hintsHeight, 0, false, false, false);
  if (!captured) {
    captionY = renderer.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() - hintsHeight - 40;
    caption = tr(STR_PREVIEW);
    captured = true;
  }
  renderer.drawCenteredText(UI_10_FONT_ID, captionY, caption);
}

void BaseTheme::drawHelpText(const GfxRenderer& renderer, Rect rect, const char* label) {
  const auto& metrics = UITheme::getInstance().getMetrics();
#if XP_UI_PREPARED_TEXT
  if (PreparedScreenText::native(renderer, SMALL_FONT_ID, label, rect.width - metrics.contentSidePadding * 2,
                                 {0, rect.y, renderer.getScreenWidth(), 0}))
    return;
#endif
  auto truncatedLabel =
      renderer.truncatedText(SMALL_FONT_ID, label, rect.width - metrics.contentSidePadding * 2, EpdFontFamily::REGULAR);
  renderer.drawCenteredText(SMALL_FONT_ID, rect.y, truncatedLabel.c_str());
}

void BaseTheme::drawTextField(const GfxRenderer& renderer, Rect rect, const int textWidth, bool cursorMode,
                              int contentStartX, int contentWidth) const {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const int lineHeight = renderer.getLineHeight(UI_12_FONT_ID);
  const int lineY = rect.y + rect.height + lineHeight + metrics.verticalSpacing;
  const int thickness = cursorMode ? metrics.textFieldCursorThickness : metrics.textFieldNormalThickness;
  if (contentWidth > 0) {
    renderer.drawLine(rect.x + contentStartX, lineY,
                      rect.x + contentStartX + contentWidth + metrics.textFieldLineEndOffset, lineY, thickness, true);
  } else {
    const int lineW = textWidth + metrics.textFieldHorizontalPadding * 2;
    const int lineStart = rect.x + (rect.width - lineW) / 2;
    renderer.drawLine(lineStart, lineY, lineStart + lineW + metrics.textFieldLineEndOffset, lineY, thickness, true);
  }
}

void BaseTheme::drawSelectionHandle(const GfxRenderer& renderer, const Rect rect, const bool left) {
  const int radius = rect.width / 2;
  renderer.fillRoundedRect(rect.x, rect.y, rect.width, rect.height, radius, Color::Black);
  renderer.fillRect(left ? rect.x + radius : rect.x, rect.y, radius, radius);
}

void BaseTheme::drawSelectionActions(const GfxRenderer& renderer, const Rect rect, const int count) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const char* labels[] = {tr(STR_LOOKUP), tr(STR_CLIP), tr(STR_BOOKMARK_OPTION)};
  for (int i = 0; i < count; ++i) {
    const Rect button = selectionGeometry::button(rect, i, metrics.menuSpacing, count);
    renderer.fillRoundedRect(button.x, button.y, button.width, button.height, metrics.controlRadius, Color::White);
    renderer.drawRoundedRect(button.x, button.y, button.width, button.height, 1, metrics.controlRadius, true);
    UITheme::drawCenteredWrappedText(renderer, button, uiScaleSpec().smallFontId, labels[i], 2, true,
                                     EpdFontFamily::REGULAR, UITheme::TextVerticalAlignment::CENTER);
  }
}
