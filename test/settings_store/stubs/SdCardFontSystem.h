#pragma once

#include <cstdint>
#include <cstdlib>

// Store tests never bind a renderer. A font lookup here would be a regression.
class SdCardFontSystem {
 public:
  int resolveFontId(const char*, uint8_t) const { std::abort(); }
};
