#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_status_preview.h>

#include "StatusLayout.h"
#include "StatusPreviewSample.h"

namespace {
class StatusPreview final : public ListBandPresentation::StatusLayer {
 public:
  StatusPreview(StatusPreviewSample* out, XpUiPlan* plan) : capture(out), plan(plan) {}
  bool prepare(GfxRenderer& renderer, int hints) {
    captureStatusLayout(renderer, &facts, nullptr);
    facts.screen_height -= hints;
    return prepareStatus(renderer, 0, false);
  }
  bool restore(GfxRenderer& renderer, const StatusPreviewSample& sample) {
    facts = sample.facts;
    return prepareStatus(renderer, sample.layoutPercent, true);
  }
  bool prepareStatus(GfxRenderer& renderer, uint16_t layoutPercent, bool restore) {
    const char* title = "";
    if (facts.title_mode == CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE)
      title = tr(STR_EXAMPLE_BOOK);
    else if (facts.title_mode == CrossPointSettings::STATUS_BAR_TITLE::CHAPTER_TITLE)
      title = tr(STR_EXAMPLE_CHAPTER);
    XpPageTarget target{};
    renderer.pageTarget(target);
    const XpAppText label{reinterpret_cast<const uint8_t*>(title), strlen(title)};
    recorded = xp_ui_plan_status_with_workspace(plan, &facts, label, &target, sizeof(*this) + (restore ? 0 : 8));
    if (!recorded) return false;
    if (restore) xp_ui_plan_status_commit(recorded, &facts, layoutPercent);
    return true;
  }
  void commit() override {
    uint16_t layoutPercent = 0;
    if (facts.show_battery) {
      facts.battery_percent = powerManager.getBatteryPercentage();
      facts.charging = gpio.isUsbConnected();
      if (facts.show_battery_percent) layoutPercent = facts.battery_percent;
    }
    facts.clock_valid = facts.clock_mode && halClock.isAvailable() &&
                        halClock.formatTime(reinterpret_cast<char*>(facts.clock), sizeof(facts.clock), facts.clock_12h);
    xp_ui_plan_status_commit(recorded, &facts, layoutPercent);
    if (capture) {
      capture->facts = facts;
      capture->layoutPercent = layoutPercent;
    }
  }

 private:
  StatusPreviewSample* capture;
  XpUiPlan* plan;
  XpPlanStatus* recorded = nullptr;
  XpEpubStatusFacts facts{};
};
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
  if (capture) {
    capture->captionX = x;
    capture->captionY = y;
  }
  if (!text(captionCommand(c, x, y), clip, caption)) return false;
  auto sample = makeUniqueNoThrow<StatusPreview>(capture, recordingList());
  if (!sample || !sample->prepare(renderer, hints)) return false;
  status(std::move(sample));
  return true;
}

bool freezeStatusPreview(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& leaf) {
  const auto& sample = *reinterpret_cast<const StatusPreviewSample*>(leaf.labels[0]);
  const auto& facts = sample.facts;
  if ((facts.show_battery && facts.show_battery_percent) || (facts.clock_available && facts.clock_mode))
    frame.popupUnderlay = ListBandPresentation::PopupUnderlay::StatusDigits;
  StatusPreview preview(nullptr, frame.recordingList());
  return frame.text(captionCommand(c, sample.captionX, sample.captionY), clip, tr(STR_PREVIEW)) &&
         preview.restore(renderer, sample);
}
#endif
