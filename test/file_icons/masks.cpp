#include <cctype>
#include <cstdint>
#include <cstring>
#include <string_view>

#include "listIcons.h"

namespace freeink::ui {
struct BitmapRef {
  const uint8_t* bits;
  int width;
};
BitmapRef bitmapFromIcon(freeink::Icon icon) { return {icon.bits, icon.w}; }
}  // namespace freeink::ui

#include "assets.inc"

struct UITheme {
  static UIIcon getFileIcon(std::string_view);
};
#include "choice.inc"

extern "C" uint8_t oldFiles(const char* name, int16_t* width) { return files(name, width); }
extern "C" uint8_t oldLibrary(const char* name, int16_t* width) { return library(name, width); }
#include "physical.inc"

extern "C" int bytesAvailable(const uint8_t* bits) {
  for (uint8_t id = 1; id <= 5; ++id) {
    if (bits == xp_browser_mask(id, 24)) return 72;
    if (bits == xp_browser_mask(id, 32)) return 128;
  }
  return 0;
}
extern "C" const uint8_t* libraryBits(uint8_t id) { return buffered(&id).bits; }
