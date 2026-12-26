

#pragma once

#include "components/themes/lyra/LyraTheme.h"

class GfxRenderer;

class Lyra3CoversTheme : public LyraTheme {
 public:
  uint8_t homeThemeKind() const override { return 2; }
};
