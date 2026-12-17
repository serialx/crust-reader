#include "RoundedRaffTheme.h"

#include <GfxRenderer.h>
#if XP_UI_PREPARED_TEXT
#include <PreparedScreenText.h>
#endif
#include <HalGPIO.h>
#include <HalStorage.h>
#include <I18n.h>

#include <algorithm>
#include <string>
#include <vector>

#include "RecentBooksStore.h"
#include "components/UITheme.h"
#include "components/icons/cover.h"
#include "fontIds.h"

namespace {
constexpr int kCoverRadius = 18;
constexpr int kMenuRadius = 30;
constexpr int kBottomRadius = 15;
constexpr int kRowRadius = 20;
constexpr int kInteractiveInsetX = 20;
constexpr int kSelectableRowGap = 6;
constexpr int kTitleFontId = UI_12_FONT_ID;  // Requested main title size: 12px
constexpr int kGuideFontId = SMALL_FONT_ID;  // Closest available to requested 6px

}  // namespace

void RoundedRaffTheme::drawTextField(const GfxRenderer& renderer, Rect rect, const int textWidth, bool cursorMode,
                                     int contentStartX, int contentWidth) const {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const int lineHeight = renderer.getLineHeight(UI_12_FONT_ID);
  const int lineY = rect.y + rect.height + lineHeight + metrics.verticalSpacing;
  const int thickness = cursorMode ? 3 : 2;

  if (contentWidth > 0) {
    renderer.drawLine(rect.x + contentStartX, lineY, rect.x + contentStartX + contentWidth - 1, lineY, thickness, true);
    return;
  }

  constexpr int hPadding = 8;
  const int lineW = textWidth + hPadding * 2;
  const int lineStart = rect.x + (rect.width - lineW) / 2;
  renderer.drawLine(lineStart, lineY, lineStart + lineW - 1, lineY, thickness, true);
}

void RoundedRaffTheme::drawButtonHints(GfxRenderer& renderer, const char* btn1, const char* btn2, const char* btn3,
                                       const char* btn4) const {
  if (buttonHintsHidden()) {
    return;
  }

  const GfxRenderer::Orientation origOrientation = renderer.getOrientation();
  renderer.setOrientation(GfxRenderer::Orientation::Portrait);

  const int pageWidth = renderer.getScreenWidth();
  const int pageHeight = renderer.getScreenHeight();
  const int sidePadding = 20;
  const int groupGap = 10;
  const int bottomMargin = 10;
  const int hintHeight = RoundedRaffMetrics::values.buttonHintsHeight - 10;  // 30px total guide height
  const int groupWidth = (pageWidth - sidePadding * 2 - groupGap) / 2;
  const int hintY = pageHeight - hintHeight - bottomMargin;

  if (renderer.getRenderMode() != GfxRenderer::BW && !renderer.grayPlanesAreAbsolute()) {
    renderer.fillRect(sidePadding, hintY, groupWidth, hintHeight, true);
    renderer.fillRect(sidePadding + groupWidth + groupGap, hintY, groupWidth, hintHeight, true);
    renderer.setOrientation(origOrientation);
    return;
  }

  const bool backDisabled = (btn1 == nullptr || btn1[0] == '\0');
#if XP_UI_PREPARED_TEXT
  const bool copyLabels = !PreparedScreenText::preparingOrReplaying(renderer);
  const bool measureLabels = !PreparedScreenText::replaying(renderer);
#else
  constexpr bool copyLabels = true;
  constexpr bool measureLabels = true;
#endif
  const int textY = measureLabels ? hintY + (hintHeight - renderer.getLineHeight(kGuideFontId)) / 2 : 0;
  // The frozen presentation owns its labels through every band.
  const std::string backCopy = copyLabels && !backDisabled ? std::string(btn1) : "";
  const std::string selectCopy = copyLabels && btn2 && *btn2 ? std::string(btn2) : "";
  const std::string upCopy = copyLabels && btn3 && *btn3 ? std::string(btn3) : "";
  const std::string downCopy = copyLabels && btn4 && *btn4 ? std::string(btn4) : "";
  const char* backLabel = copyLabels ? backCopy.c_str() : btn1;
  const char* selectText = !copyLabels && btn2 ? btn2 : selectCopy.c_str();
  const char* upText = !copyLabels && btn3 ? btn3 : upCopy.c_str();
  const char* downText = !copyLabels && btn4 ? btn4 : downCopy.c_str();
  const int leftGroupX = sidePadding;
  const int rightGroupX = leftGroupX + groupWidth + groupGap;

  // Ensure button hints always "win" visually even if other elements accidentally render into this area.
  renderer.fillRect(leftGroupX, hintY, groupWidth, hintHeight, false);
  renderer.fillRect(rightGroupX, hintY, groupWidth, hintHeight, false);

  renderer.drawRoundedRect(leftGroupX, hintY, groupWidth, hintHeight, 2, kBottomRadius, true);
  const int selectWidth = measureLabels ? renderer.getTextWidth(kGuideFontId, selectText, EpdFontFamily::REGULAR) : 0;
  const int downWidth = measureLabels ? renderer.getTextWidth(kGuideFontId, downText, EpdFontFamily::REGULAR) : 0;
  constexpr int innerEdgePadding = 16;

  const int backX = leftGroupX + innerEdgePadding;
  const int selectX = leftGroupX + groupWidth - innerEdgePadding - selectWidth;
  const int upX = rightGroupX + innerEdgePadding;
  const int downX = rightGroupX + groupWidth - innerEdgePadding - downWidth;

  if (!backDisabled) {
    renderer.drawText(kGuideFontId, backX, textY, backLabel, true, EpdFontFamily::REGULAR);
  }
  renderer.drawText(kGuideFontId, selectX, textY, selectText, true, EpdFontFamily::REGULAR);

  renderer.drawRoundedRect(rightGroupX, hintY, groupWidth, hintHeight, 2, kBottomRadius, true);

  renderer.drawText(kGuideFontId, upX, textY, upText, true, EpdFontFamily::REGULAR);
  renderer.drawText(kGuideFontId, downX, textY, downText, true, EpdFontFamily::REGULAR);

  renderer.setOrientation(origOrientation);
}
