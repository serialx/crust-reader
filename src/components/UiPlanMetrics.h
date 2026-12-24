#pragma once

#include <GfxRenderer.h>

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
#include <memory>

// Start before row measurement. Binding consumes the scope, including on failure.
class UiPlanMetrics {
  const XpLoadedFonts* fonts;

 public:
  explicit UiPlanMetrics(const XpLoadedFonts* owner) : fonts(owner && xp_font_files_begin(owner) ? owner : nullptr) {}
  bool active() const { return fonts != nullptr; }
  void measureSpace(int font, uint8_t styles = 1) const {
    if (fonts) xp_font_screen_page_pixels(fonts, font, " ", styles);
  }
  static std::unique_ptr<char[]> fitTitle(const GfxRenderer& renderer, int font, const char* text, int width,
                                          uint8_t style);
  ~UiPlanMetrics() {
    if (fonts) xp_font_files_cancel(fonts);
  }
  UiPlanMetrics(const UiPlanMetrics&) = delete;
  UiPlanMetrics& operator=(const UiPlanMetrics&) = delete;
};
#endif
