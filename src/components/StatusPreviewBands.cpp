#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <I18n.h>
#include <xp_status_preview.h>

#include "StatusLayout.h"
#include "StatusPreviewSample.h"

namespace {
const char* previewTitle(const XpEpubStatusFacts& facts) {
  if (facts.title_mode == CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE) return tr(STR_EXAMPLE_BOOK);
  if (facts.title_mode == CrossPointSettings::STATUS_BAR_TITLE::CHAPTER_TITLE) return tr(STR_EXAMPLE_CHAPTER);
  return "";
}

XpUiCommand captionCommand(const XpUiCommand& c, int x, int y) {
  auto label = c;
  label.font = UI_10_FONT_ID;
  label.max_lines = 0;
  label.paint = 0;
  label.style = 0;
  label.rect.x = x;
  label.rect.y = y;
  return label;
}
}  // namespace

bool ListBandPresentation::statusPreview(const XpUiCommand& c, XpUiRect clip, int captionPadding,
                                         StatusPreviewSample* capture) {
  const int hints = UITheme::getInstance().getMetrics().buttonHintsHeight;
  const char* caption = tr(STR_PREVIEW);
  const int x = (renderer.getScreenWidth() - renderer.getTextWidth(UI_10_FONT_ID, caption)) / 2;
  const int y = renderer.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() - hints - captionPadding;
  capture->captionX = x;
  capture->captionY = y;
  if (!text(captionCommand(c, x, y), clip, caption)) return false;
  captureStatusLayout(renderer, &capture->facts, nullptr);
  capture->facts.screen_height -= hints;
  preview = {capture, nullptr, previewTitle(capture->facts)};
  return true;
}

void ListBandPresentation::sampleStatus() {
  auto& sample = *preview.capture;
  auto& facts = sample.facts;
  sample.layoutPercent = 0;
  if (facts.show_battery) {
    facts.battery_percent = powerManager.getBatteryPercentage();
    facts.charging = gpio.isUsbConnected();
    if (facts.show_battery_percent) sample.layoutPercent = facts.battery_percent;
  }
  facts.clock_valid = facts.clock_mode && halClock.isAvailable() &&
                      halClock.formatTime(reinterpret_cast<char*>(facts.clock), sizeof(facts.clock), facts.clock_12h);
}

bool freezeStatusPreview(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& leaf) {
  const auto& sample = *reinterpret_cast<const StatusPreviewSample*>(leaf.labels[0]);
  const auto& facts = sample.facts;
  if ((facts.show_battery && facts.show_battery_percent) || (facts.clock_available && facts.clock_mode))
    frame.popupUnderlay = ListBandPresentation::PopupUnderlay::StatusDigits;
  if (!frame.text(captionCommand(c, sample.captionX, sample.captionY), clip, tr(STR_PREVIEW))) return false;
  frame.preview = {nullptr, &sample, previewTitle(facts)};
  return true;
}
#endif
