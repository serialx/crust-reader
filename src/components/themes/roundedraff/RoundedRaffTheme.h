#pragma once

#include "components/themes/BaseTheme.h"

class GfxRenderer;

class RoundedRaffTheme : public BaseTheme {
 public:
  uint8_t homeThemeKind() const override { return 3; }

#if !FREEINK_BAND_ONLY || XP_FBF_COMPARE || defined(XP_APP_TEST)
  void drawButtonHints(GfxRenderer& renderer, const char* btn1, const char* btn2, const char* btn3,
                       const char* btn4) const override;
#endif
};
